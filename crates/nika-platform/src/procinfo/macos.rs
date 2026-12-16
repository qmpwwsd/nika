//! macOS: `proc_pidinfo` (flavor `PROC_PIDTBSDINFO`) for the start time and the status,
//! `proc_pidpath` for the program.
//!
//! The conversion of the start time is a pure function, so its overflow rule is tested on every
//! OS. The calls themselves are built only for macOS.

#[cfg(target_os = "macos")]
pub(super) use self::os::{executable, start_time};

/// The start time in microseconds since the Unix epoch, from the seconds and microseconds the
/// kernel reports. `None` when the result does not fit a `u64`, or when `micros` is a second or
/// more, which no valid `timeval` holds.
pub(super) fn micros_since_epoch(seconds: u64, micros: u64) -> Option<u64> {
    if micros >= 1_000_000 {
        return None;
    }
    seconds.checked_mul(1_000_000)?.checked_add(micros)
}

#[cfg(target_os = "macos")]
mod os {
    use std::ffi::OsString;
    use std::io;
    use std::mem::{MaybeUninit, size_of};
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;

    use super::micros_since_epoch;
    use crate::procinfo::{ProcError, ProcStart, error_of_io};

    /// The kernel's own number for a process id: a signed 32-bit value. An id above it names no
    /// process.
    fn raw_pid(pid: u32) -> Result<i32, ProcError> {
        i32::try_from(pid).map_err(|_| ProcError::Gone)
    }

    /// The BSD info of a process that is still running: a zombie (an exit not yet reaped) is
    /// [`ProcError::Gone`], as is a process that does not exist.
    fn running(pid: i32) -> Result<libc::proc_bsdinfo, ProcError> {
        let info = bsd_info(pid)?;
        not_zombie(info.pbi_status)?;
        Ok(info)
    }

    /// A zombie is a process that has exited and is not yet reaped. `bsd_info` asks the kernel to
    /// answer for it too, and it does, with this status, so the status is what says it is gone.
    fn not_zombie(status: u32) -> Result<(), ProcError> {
        if status == libc::SZOMB {
            Err(ProcError::Gone)
        } else {
            Ok(())
        }
    }

    #[allow(
        unsafe_code,
        reason = "proc_pidinfo fills a caller-owned proc_bsdinfo, which is then read"
    )]
    fn bsd_info(pid: i32) -> Result<libc::proc_bsdinfo, ProcError> {
        // The `arg` of `proc_pidinfo` for this flavor is the zombie flag: with 0 the call fails
        // for a process that has exited and is not reaped, with 1 it answers with the status
        // `SZOMB` (measured on macOS, see `neg_exited_but_not_reaped_is_gone`).
        const INCLUDE_ZOMBIES: u64 = 1;
        let size =
            i32::try_from(size_of::<libc::proc_bsdinfo>()).map_err(|_| ProcError::Unreadable)?;
        let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        // SAFETY: `info` is writable for `size` bytes, the size passed, and the call writes at
        // most that many.
        let written = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                INCLUDE_ZOMBIES,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if written <= 0 {
            return Err(error_of_io(&io::Error::last_os_error()));
        }
        if written != size {
            return Err(ProcError::Unreadable);
        }
        // SAFETY: the call wrote the whole structure (`written == size`), and every field of it
        // is an integer or an array of integers, valid for any bit pattern; it was zeroed first.
        Ok(unsafe { info.assume_init() })
    }

    #[allow(
        unsafe_code,
        reason = "proc_pidpath fills a caller-owned byte buffer, of which the written part is read"
    )]
    fn pid_path(pid: i32) -> Result<PathBuf, ProcError> {
        let capacity =
            u32::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).map_err(|_| ProcError::Unreadable)?;
        let mut buf = vec![0_u8; capacity as usize];
        // SAFETY: `buf` is writable for `capacity` bytes, the size passed.
        let written = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), capacity) };
        if written <= 0 {
            return Err(error_of_io(&io::Error::last_os_error()));
        }
        buf.truncate(usize::try_from(written).map_err(|_| ProcError::Unreadable)?);
        Ok(PathBuf::from(OsString::from_vec(buf)))
    }

    /// See [`crate::procinfo::start_time`].
    pub(crate) fn start_time(pid: u32) -> Result<ProcStart, ProcError> {
        let info = running(raw_pid(pid)?)?;
        micros_since_epoch(info.pbi_start_tvsec, info.pbi_start_tvusec)
            .map(ProcStart)
            .ok_or(ProcError::Unreadable)
    }

    /// See [`crate::procinfo::executable`].
    pub(crate) fn executable(pid: u32) -> Result<PathBuf, ProcError> {
        let pid = raw_pid(pid)?;
        // One liveness check for both facts: an exited process is gone whatever `proc_pidpath`
        // would say about it.
        running(pid)?;
        // A path that does not resolve is a deleted program, not a missing process.
        std::fs::canonicalize(pid_path(pid)?).map_err(|_| ProcError::Unreadable)
    }

    #[cfg(test)]
    mod tests {
        use super::{ProcError, not_zombie};

        #[test]
        fn pos_the_zombie_status_is_gone() {
            assert_eq!(not_zombie(libc::SZOMB), Err(ProcError::Gone));
        }

        #[test]
        fn neg_every_other_status_is_alive() {
            // SIDL, SRUN, SSLEEP and SSTOP of `sys/proc.h`.
            for status in 1..libc::SZOMB {
                assert_eq!(not_zombie(status), Ok(()), "status {status}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::micros_since_epoch;

    #[test]
    fn pos_seconds_and_micros_make_micros_since_the_epoch() {
        assert_eq!(micros_since_epoch(0, 0), Some(0));
        assert_eq!(micros_since_epoch(1, 0), Some(1_000_000));
        assert_eq!(
            micros_since_epoch(1_800_000_000, 123_456),
            Some(1_800_000_000_123_456)
        );
    }

    #[test]
    fn pos_the_largest_value_that_fits_is_exact() {
        let seconds = u64::MAX / 1_000_000;
        let micros = u64::MAX - seconds * 1_000_000;
        assert_eq!(micros_since_epoch(seconds, micros), Some(u64::MAX));
    }

    #[test]
    fn neg_microseconds_of_a_second_or_more_are_no_time() {
        assert_eq!(micros_since_epoch(1, 999_999), Some(1_999_999));
        assert_eq!(micros_since_epoch(1, 1_000_000), None);
        assert_eq!(micros_since_epoch(0, u64::MAX), None);
    }

    #[test]
    fn neg_overflow_is_none_and_never_a_panic() {
        assert_eq!(micros_since_epoch(u64::MAX, 0), None);
        assert_eq!(micros_since_epoch(u64::MAX / 1_000_000 + 1, 0), None);
        assert_eq!(micros_since_epoch(u64::MAX / 1_000_000, u64::MAX), None);
        // The seconds fit on their own; adding the microseconds is what overflows.
        assert_eq!(micros_since_epoch(u64::MAX / 1_000_000, 999_999), None);
    }
}
