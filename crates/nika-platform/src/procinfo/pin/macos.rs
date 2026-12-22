//! macOS: the audit token of the peer (`LOCAL_PEERTOKEN`) and `proc_pidpath_audittoken`.
//!
//! The token names the pid and its pid version. The kernel changes the version on exec and on
//! reuse of the id, so a call that takes the token fails once the process it was taken from is
//! no longer the same image. The reading of the pid out of a token is a pure function, tested on
//! every OS; the calls themselves are built only for macOS.

#[cfg(target_os = "macos")]
pub(super) use self::os::Pin;

/// The kernel's audit token (`audit_token_t`): eight 32-bit values.
pub(super) type AuditToken = [u32; 8];

/// Where the pid is in an audit token (`audit_token_to_pid`).
const PID_AT: usize = 5;

/// The pid an audit token names. `None` for a value that is no process id (zero, or one that
/// does not fit the kernel's signed 32-bit id).
pub(super) fn pid_of_token(token: &AuditToken) -> Option<u32> {
    let pid = token[PID_AT];
    i32::try_from(pid).ok().filter(|pid| *pid > 0)?;
    Some(pid)
}

#[cfg(target_os = "macos")]
mod os {
    use std::ffi::{OsString, c_int, c_void};
    use std::io;
    use std::mem::size_of;
    use std::os::fd::{AsRawFd, RawFd};
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;

    use super::{AuditToken, pid_of_token};
    use crate::procinfo::{ProcError, ProcStart, error_of_io, start_time};

    #[allow(
        unsafe_code,
        reason = "libproc's proc_pidpath_audittoken has no binding in the libc crate"
    )]
    unsafe extern "C" {
        /// Fills `buffer` with the path of the program of the process the token names and
        /// returns its length, or 0 with `errno` set (it fails when the token's pid version no
        /// longer matches).
        fn proc_pidpath_audittoken(
            audittoken: *mut AuditToken,
            buffer: *mut c_void,
            buffersize: u32,
        ) -> c_int;
    }

    /// The audit token of the peer of the connected socket `fd`.
    #[allow(
        unsafe_code,
        reason = "LOCAL_PEERTOKEN fills an audit token this function owns"
    )]
    fn peer_token(fd: RawFd) -> io::Result<AuditToken> {
        let mut token: AuditToken = [0; 8];
        let want = size_of::<AuditToken>();
        let mut len =
            libc::socklen_t::try_from(want).map_err(|_| io::Error::other("token too large"))?;
        // SAFETY: `token` is writable for `len` bytes and `len` is a live in-out pointer, both
        // for the length of the call; `fd` is a socket borrowed from a `UnixStream` that
        // outlives the call.
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_LOCAL,
                libc::LOCAL_PEERTOKEN,
                (&raw mut token).cast(),
                &raw mut len,
            )
        };
        if rc != 0 {
            Err(io::Error::last_os_error())
        } else if usize::try_from(len).ok() != Some(want) {
            Err(io::Error::from(io::ErrorKind::InvalidData))
        } else {
            Ok(token)
        }
    }

    /// The path of the program of the process `token` names, as the kernel gives it.
    #[allow(
        unsafe_code,
        reason = "proc_pidpath_audittoken fills a caller-owned byte buffer, of which the written part is read"
    )]
    fn path_of_token(token: &AuditToken) -> Result<PathBuf, ProcError> {
        let mut token = *token;
        let capacity =
            u32::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).map_err(|_| ProcError::Unreadable)?;
        let mut buf = vec![0_u8; capacity as usize];
        // SAFETY: `token` is a live, writable token (the call only reads it) and `buf` is
        // writable for `capacity` bytes, the size passed.
        let written =
            unsafe { proc_pidpath_audittoken(&raw mut token, buf.as_mut_ptr().cast(), capacity) };
        if written <= 0 {
            return Err(error_of_io(&io::Error::last_os_error()));
        }
        buf.truncate(usize::try_from(written).map_err(|_| ProcError::Unreadable)?);
        Ok(PathBuf::from(OsString::from_vec(buf)))
    }

    /// When the process `pid` started, read between two uses of the token that both succeed, so
    /// that it is the start of the process the token names. `None` when either fails (the
    /// process has exec'd, exited or lost its id).
    fn start_of(pid: u32, token: &AuditToken) -> Option<ProcStart> {
        path_of_token(token).ok()?;
        let start = start_time(pid).ok()?;
        path_of_token(token).ok()?;
        Some(start)
    }

    /// The peer of one connection, as the audit token names it.
    #[derive(Debug)]
    pub(crate) struct Pin {
        pid: u32,
        token: AuditToken,
        start: Option<ProcStart>,
    }

    impl Pin {
        /// The token alone ties the reading to the connection, so the moment of the accept is
        /// not needed here.
        pub(crate) fn of_unix_stream(
            stream: &UnixStream,
            _accepted: ProcStart,
        ) -> io::Result<Self> {
            let token = peer_token(stream.as_raw_fd())?;
            let pid =
                pid_of_token(&token).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
            let start = start_of(pid, &token);
            Ok(Self { pid, token, start })
        }

        pub(crate) fn pid(&self) -> u32 {
            self.pid
        }

        pub(crate) fn start(&self) -> Option<ProcStart> {
            self.start
        }

        pub(crate) fn executable(&self) -> Result<PathBuf, ProcError> {
            // A path that does not resolve is a deleted program, not a missing process.
            std::fs::canonicalize(path_of_token(&self.token)?).map_err(|_| ProcError::Unreadable)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pid_of_token;

    /// An audit token as the kernel gives it: eight 32-bit values, of which the sixth is the pid.
    fn token(pid: u32) -> [u32; 8] {
        [501, 501, 20, 501, 20, pid, 0, 7]
    }

    #[test]
    fn pos_the_sixth_value_of_a_token_is_the_pid() {
        assert_eq!(pid_of_token(&token(4242)), Some(4242));
        assert_eq!(pid_of_token(&token(1)), Some(1));
    }

    #[test]
    fn neg_a_token_with_no_pid_or_a_negative_one_names_no_process() {
        assert_eq!(pid_of_token(&token(0)), None);
        assert_eq!(pid_of_token(&token(u32::MAX)), None);
        assert_eq!(pid_of_token(&token(1 << 31)), None);
    }
}
