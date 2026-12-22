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
    /// the accept. `accepted` is the moment of the accept, on the clock of
    /// [`clock_now`](super::clock_now).
    ///
    /// # Errors
    ///
    /// The OS error when the peer cannot be read from the connection, `InvalidData` when what
    /// it gives names no process, or (Linux without `SO_PEERPIDFD`) names a process that started
    /// after the accept.
    #[cfg(unix)]
    pub fn of_unix_stream(stream: &UnixStream, accepted: ProcStart) -> io::Result<Self> {
        sys::Pin::of_unix_stream(stream, accepted).map(Self)
    }

    /// Pins the client process of the pipe instance `pipe`, right after the accept: opens a
    /// handle to it and keeps it. `accepted` is the moment of the accept, on the clock of
    /// [`clock_now`](super::clock_now).
    ///
    /// # Errors
    ///
    /// The OS error when the client cannot be read from the pipe or opened, `InvalidData` when
    /// the pipe names no process or a process that started after the accept.
    #[cfg(windows)]
    pub fn of_pipe(pipe: BorrowedHandle<'_>, accepted: ProcStart) -> io::Result<Self> {
        sys::Pin::of_pipe(pipe, accepted).map(Self)
    }

    /// The handle to the pinned process, for the calls of the channel that take one.
    #[cfg(windows)]
    pub(crate) fn process(&self) -> &super::ProcessHandle {
        self.0.process()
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

    /// The program the peer of a connection accepted at `accepted` is known to run, for a check
    /// against a program it must be. `None` when the process is gone, its program changed where
    /// the OS tells it (macOS), or it has no start or one later than `accepted`: it cannot be
    /// the process that connected.
    #[must_use]
    pub fn verified_program(&self, accepted: ProcStart) -> Option<PathBuf> {
        self.start()
            .filter(|start| not_started_after(*start, accepted))?;
        self.executable().ok()
    }
}

/// Whether a process that started at `start` can be the one that connected at `accepted`: it
/// started at or before the accept, never after. A start within the same clock tick of the accept
/// passes.
fn not_started_after(start: ProcStart, accepted: ProcStart) -> bool {
    start <= accepted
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

    use super::{ProcError, ProcStart, io_error_of, not_started_after};

    #[test]
    fn pos_a_process_that_started_before_or_at_the_accept_may_be_the_peer() {
        assert!(not_started_after(ProcStart(100), ProcStart(101)));
        assert!(not_started_after(ProcStart(101), ProcStart(101)));
    }

    #[test]
    fn neg_a_process_that_started_after_the_accept_is_not_the_peer() {
        assert!(!not_started_after(ProcStart(102), ProcStart(101)));
        assert!(!not_started_after(ProcStart(u64::MAX), ProcStart(0)));
    }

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
