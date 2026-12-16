//! macOS: `sysctl` (`KERN_PROC_PID`) for the parent, the start time and the status,
//! `proc_pidpath` for the program, the calendar clock for the current moment.
//!
//! `sysctl` and not `proc_pidinfo`, because `proc_pidinfo` refuses the process of another user
//! (`EPERM`), and a walk up a shell's parents passes through processes of root.
//!
//! The reading of a record is a pure function over bytes, so it is tested on every OS. The calls
//! themselves are built only for macOS.

use super::{ProcError, ProcStart};

#[cfg(target_os = "macos")]
pub(super) use self::os::{clock_now, executable, parent_and_start, start_time};

/// The length of the kernel's record of one process (`struct kinfo_proc`) on 64-bit macOS. The
/// `libc` crate has no type for it, so the places of its fields are written here. A kernel with
/// another layout gives another length, or another id at [`PID_AT`], and is refused.
const RECORD_BYTES: usize = 648;
/// Where the seconds of the start time are (`p_starttime.tv_sec`, 8 bytes).
const START_SECONDS_AT: usize = 0;
/// Where the microseconds of the start time are (`p_starttime.tv_usec`, 4 bytes).
const START_MICROS_AT: usize = 8;
/// Where the status is (`p_stat`, 1 byte).
const STATUS_AT: usize = 36;
/// Where the process id is (`p_pid`, 4 bytes).
const PID_AT: usize = 40;
/// Where the parent's process id is (`e_ppid`, 4 bytes).
const PARENT_AT: usize = 560;
/// The status of a process that has exited and is not yet reaped (`SZOMB`).
const ZOMBIE: u32 = 5;

/// The start time in microseconds since the Unix epoch, from the seconds and microseconds the
/// kernel reports. `None` when the result does not fit a `u64`, or when `micros` is a second or
/// more, which no valid `timeval` holds.
pub(super) fn micros_since_epoch(seconds: u64, micros: u64) -> Option<u64> {
    if micros >= 1_000_000 {
        return None;
    }
    seconds.checked_mul(1_000_000)?.checked_add(micros)
}

/// A zombie is a process that has exited and is not yet reaped. The kernel still answers for it,
/// with this status, so the status is what says it is gone.
fn not_zombie(status: u32) -> Result<(), ProcError> {
    if status == ZOMBIE {
        Err(ProcError::Gone)
    } else {
        Ok(())
    }
}

/// The `N` bytes of `record` that start at `at`.
fn bytes_at<const N: usize>(record: &[u8], at: usize) -> Result<[u8; N], ProcError> {
    record
        .get(at..at + N)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(ProcError::Unreadable)
}

/// The parent's id and the start time of the process `pid`, from the kernel's record of it.
///
/// No record at all is [`ProcError::Gone`] (what the kernel answers for an id that names no
/// process), as is a zombie. A record of another length or of another process, a time that is not
/// one and a negative parent are [`ProcError::Unreadable`].
pub(super) fn parent_and_start_from_record(
    pid: u32,
    record: &[u8],
) -> Result<(u32, ProcStart), ProcError> {
    if record.is_empty() {
        return Err(ProcError::Gone);
    }
    if record.len() != RECORD_BYTES
        || u32::try_from(i32::from_ne_bytes(bytes_at(record, PID_AT)?)) != Ok(pid)
    {
        return Err(ProcError::Unreadable);
    }
    let [status] = bytes_at(record, STATUS_AT)?;
    not_zombie(u32::from(status))?;
    let seconds = u64::try_from(i64::from_ne_bytes(bytes_at(record, START_SECONDS_AT)?));
    let micros = u64::try_from(i32::from_ne_bytes(bytes_at(record, START_MICROS_AT)?));
    let (Ok(seconds), Ok(micros)) = (seconds, micros) else {
        return Err(ProcError::Unreadable);
    };
    let start = micros_since_epoch(seconds, micros).ok_or(ProcError::Unreadable)?;
    let parent = u32::try_from(i32::from_ne_bytes(bytes_at(record, PARENT_AT)?))
        .map_err(|_| ProcError::Unreadable)?;
    Ok((parent, ProcStart(start)))
}

#[cfg(target_os = "macos")]
mod os {
    use std::ffi::OsString;
    use std::io;
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::ptr;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{RECORD_BYTES, parent_and_start_from_record};
    use crate::procinfo::{ProcError, ProcStart, error_of_io};

    /// The kernel's own number for a process id: a signed 32-bit value. An id above it names no
    /// process.
    fn raw_pid(pid: u32) -> Result<i32, ProcError> {
        i32::try_from(pid).map_err(|_| ProcError::Gone)
    }

    /// The kernel's record of the process `pid`, empty when there is no such process. It answers
    /// for every user's process (`pos_start_time_and_parent_of_pid_1_are_readable`).
    #[allow(
        unsafe_code,
        reason = "sysctl fills a byte buffer this function owns, of which the written part is kept"
    )]
    fn record(pid: i32) -> Result<Vec<u8>, ProcError> {
        let mut name = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
        let parts = u32::try_from(name.len()).map_err(|_| ProcError::Unreadable)?;
        let mut record = vec![0_u8; RECORD_BYTES];
        let mut len = record.len();
        // SAFETY: `name` holds the `parts` numbers the call reads; `record` is writable for `len`
        // bytes and `len` is a live in-out pointer; no new value is set (a null pointer of
        // length 0).
        let rc = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                parts,
                record.as_mut_ptr().cast(),
                &raw mut len,
                ptr::null_mut(),
                0,
            )
        };
        if rc != 0 {
            return Err(error_of_io(&io::Error::last_os_error()));
        }
        record.truncate(len);
        Ok(record)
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

    /// See [`crate::procinfo::parent_and_start`].
    pub(crate) fn parent_and_start(pid: u32) -> Result<(u32, ProcStart), ProcError> {
        parent_and_start_from_record(pid, &record(raw_pid(pid)?)?)
    }

    /// See [`crate::procinfo::start_time`].
    pub(crate) fn start_time(pid: u32) -> Result<ProcStart, ProcError> {
        parent_and_start(pid).map(|(_, start)| start)
    }

    /// See [`crate::procinfo::executable`].
    pub(crate) fn executable(pid: u32) -> Result<PathBuf, ProcError> {
        // One liveness check for both facts: an exited process is gone whatever `proc_pidpath`
        // would say about it.
        parent_and_start(pid)?;
        // A path that does not resolve is a deleted program, not a missing process.
        std::fs::canonicalize(pid_path(raw_pid(pid)?)?).map_err(|_| ProcError::Unreadable)
    }

    /// See [`crate::procinfo::clock_now`]. std reads the calendar clock (`CLOCK_REALTIME`), the
    /// one the kernel stamps a process start with.
    pub(crate) fn clock_now() -> ProcStart {
        let micros = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| u64::try_from(since.as_micros()).ok());
        ProcStart(micros.unwrap_or(0))
    }

    #[cfg(test)]
    mod tests {
        use super::super::not_zombie;
        use crate::procinfo::ProcError;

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
    use super::{ProcError, ProcStart, micros_since_epoch, parent_and_start_from_record};

    /// A process record as `sysctl` gives it: 648 bytes, with the fields the parser reads.
    fn record(pid: i32, parent: i32, status: u8, seconds: i64, micros: i32) -> Vec<u8> {
        let mut record = vec![0_u8; 648];
        record[0..8].copy_from_slice(&seconds.to_ne_bytes());
        record[8..12].copy_from_slice(&micros.to_ne_bytes());
        record[36] = status;
        record[40..44].copy_from_slice(&pid.to_ne_bytes());
        record[560..564].copy_from_slice(&parent.to_ne_bytes());
        record
    }

    #[test]
    fn pos_a_record_gives_the_parent_and_the_start() {
        // SRUN.
        let running = record(4242, 777, 2, 1_800_000_000, 123_456);
        assert_eq!(
            parent_and_start_from_record(4242, &running),
            Ok((777, ProcStart(1_800_000_000_123_456)))
        );
    }

    #[test]
    fn neg_an_empty_record_is_gone() {
        assert_eq!(
            parent_and_start_from_record(4242, &[]),
            Err(ProcError::Gone)
        );
    }

    #[test]
    fn neg_a_record_of_another_length_is_unreadable() {
        let mut short = record(4242, 1, 2, 1, 0);
        short.pop();
        let mut long = record(4242, 1, 2, 1, 0);
        long.push(0);
        for record in [short, long] {
            assert_eq!(
                parent_and_start_from_record(4242, &record),
                Err(ProcError::Unreadable)
            );
        }
    }

    #[test]
    fn neg_a_record_of_another_process_is_unreadable() {
        assert_eq!(
            parent_and_start_from_record(4243, &record(4242, 1, 2, 1, 0)),
            Err(ProcError::Unreadable)
        );
    }

    #[test]
    fn neg_a_zombie_record_is_gone() {
        // SZOMB.
        assert_eq!(
            parent_and_start_from_record(4242, &record(4242, 1, 5, 1, 0)),
            Err(ProcError::Gone)
        );
    }

    #[test]
    fn neg_a_record_with_a_bad_time_or_parent_is_unreadable() {
        for bad in [
            record(4242, 1, 2, -1, 0),
            record(4242, 1, 2, i64::MAX, 0),
            record(4242, 1, 2, 1, 1_000_000),
            record(4242, 1, 2, 1, -1),
            record(4242, -1, 2, 1, 0),
        ] {
            assert_eq!(
                parent_and_start_from_record(4242, &bad),
                Err(ProcError::Unreadable),
                "{bad:?}"
            );
        }
    }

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
