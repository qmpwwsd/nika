//! The process at the other end of a connection, pinned when the connection is accepted.
//!
//! A program can change what it is after it connects: it execs another program (Unix), or it
//! hands the connection to another process and exits (Windows). Facts read later by process id
//! then describe a process that is not the one that connected, or none at all. A [`PinnedPeer`]
//! is taken at accept, from what the OS ties to the connection itself, and every fact it gives
//! is read from the process it pinned, never from a process id looked up again:
//!
//! - macOS: the audit token of the peer (`LOCAL_PEERTOKEN`). It holds the pid and a pid version
//!   that the kernel changes on exec, so the program path read with it
//!   (`proc_pidpath_audittoken`) fails once the peer has exec'd or its pid was reused.
//! - Linux: a pidfd of the peer (`SO_PEERPIDFD`, kernel 6.5 and later; before that
//!   `pidfd_open` of the id `SO_PEERCRED` gives, checked against the moment of the accept). The
//!   kernel has no exec marker, so a program that connects and then execs shows its new program:
//!   connect-then-exec stays open on Linux (owner R-29, part of the S17 residual).
//! - Windows: a handle to the process, opened at accept and kept with the connection. Windows
//!   has no exec. A process that hands the pipe to another and exits leaves a pin that names
//!   the gone process, so the program check fails.

use std::io;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use std::os::windows::io::BorrowedHandle;
use std::path::PathBuf;

use super::{ProcError, ProcStart};

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use self::linux as sys;
#[cfg(target_os = "macos")]
use self::macos as sys;
#[cfg(windows)]
use self::windows as sys;

/// A peer process, pinned at accept. See the module for what each OS pins.
///
/// It is an owned resource on Linux (a pidfd) and on Windows (a process handle), so it lives
/// as long as the connection it came with.
#[derive(Debug)]
pub struct PinnedPeer(sys::Pin);

impl PinnedPeer {
    /// Pins the process at the other end of the accepted connection `stream`, right after
    /// the accept.
    ///
    /// # Errors
    ///
    /// The OS error when the peer cannot be read from the connection, `InvalidData` when what
    /// it gives names no process, or (Linux without `SO_PEERPIDFD`) names a process that started
    /// after the accept.
    #[cfg(unix)]
    pub fn of_unix_stream(stream: &UnixStream) -> io::Result<Self> {
        sys::Pin::of_unix_stream(stream).map(Self)
    }

    /// Pins the client process of the pipe instance `pipe`, right after the accept: opens a
    /// handle to it and keeps it.
    ///
    /// # Errors
    ///
    /// The OS error when the client cannot be read from the pipe or opened, `InvalidData` when
    /// the pipe names no process.
    #[cfg(windows)]
    pub fn of_pipe(pipe: BorrowedHandle<'_>) -> io::Result<Self> {
        sys::Pin::of_pipe(pipe).map(Self)
    }

    /// The process id of the pinned process, as the connection gave it at accept.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.0.pid()
    }

    /// When the pinned process started, read at accept. `None` when it was not possible to tie
    /// the reading to the pinned process (it had already exec'd or exited, or its id was
    /// already reused).
    #[must_use]
    pub fn start(&self) -> Option<ProcStart> {
        self.0.start()
    }

    /// The real path of the program the pinned process runs, read from the pin and never from a
    /// process id looked up again.
    ///
    /// # Errors
    ///
    /// [`ProcError::Gone`] when the pinned process has exited (macOS: or has exec'd another
    /// program, which the audit token no longer names), [`ProcError::Denied`] when the OS
    /// refuses, [`ProcError::Unreadable`] for any other failure, among them a program whose file
    /// is gone.
    pub fn executable(&self) -> Result<PathBuf, ProcError> {
        self.0.executable()
    }
}

/// What a failed process lookup is as an error of a pin's constructor.
#[cfg(any(windows, test))]
fn io_error_of(e: ProcError) -> io::Error {
    io::Error::new(
        match e {
            ProcError::Gone => io::ErrorKind::NotFound,
            ProcError::Denied => io::ErrorKind::PermissionDenied,
            ProcError::Unreadable => io::ErrorKind::Other,
        },
        e,
    )
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{ProcError, io_error_of};

    #[test]
    fn pos_a_gone_process_is_not_found() {
        assert_eq!(io_error_of(ProcError::Gone).kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn neg_a_refusal_and_an_unreadable_answer_are_not_not_found() {
        assert_eq!(
            io_error_of(ProcError::Denied).kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            io_error_of(ProcError::Unreadable).kind(),
            io::ErrorKind::Other
        );
    }
}
