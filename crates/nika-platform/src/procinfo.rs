//! Facts about another process: when it started, which program it runs, whether it is gone.
//!
//! The host uses them to check who is on the other end of the channel: the pair (process id,
//! start time) names one process even when the OS reuses the id, and the program path shows
//! whether that process is nika.
//!
//! An exited process is [`ProcError::Gone`] on every OS, also while it is not yet reaped (a
//! zombie on Unix) or while a handle to it is still open (Windows).

use std::fmt;
use std::io;
use std::path::PathBuf;

pub use nika_kernel::proc::ProcStart;

// The Linux parser is a pure function of bytes, so it is built for the tests of every OS.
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

/// Why a process fact could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcError {
    /// There is no such process, or it has exited (also while it is not yet reaped or a handle
    /// to it is still open).
    Gone,
    /// The OS refused to tell this user about that process.
    Denied,
    /// The process is there but the answer is not usable: a short or garbled read, or a path
    /// that no longer resolves (a deleted program).
    Unreadable,
}

impl fmt::Display for ProcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Gone => "the process has exited or does not exist",
            Self::Denied => "the OS does not tell this user about that process",
            Self::Unreadable => "the OS gave no usable answer about that process",
        })
    }
}

impl std::error::Error for ProcError {}

/// When the process `pid` started. Values compare only on one machine and one boot; the unit
/// depends on the OS (see [`ProcStart`]).
///
/// # Errors
///
/// [`ProcError::Gone`] when there is no such process or it has exited, [`ProcError::Denied`]
/// when the OS refuses, [`ProcError::Unreadable`] for any other failure.
pub fn start_time(pid: u32) -> Result<ProcStart, ProcError> {
    if pid == 0 {
        return Err(ProcError::Gone);
    }
    sys::start_time(pid)
}

/// The real path (every link resolved) of the program the process `pid` runs.
///
/// # Errors
///
/// [`ProcError::Gone`] when there is no such process or it has exited, [`ProcError::Denied`]
/// when the OS refuses, [`ProcError::Unreadable`] for any other failure, among them a program
/// whose file is gone (Linux shows it as `… (deleted)`, which no longer resolves).
pub fn executable(pid: u32) -> Result<PathBuf, ProcError> {
    if pid == 0 {
        return Err(ProcError::Gone);
    }
    sys::executable(pid)
}

/// The real path of the program this process runs, to compare with [`executable`] of another
/// process.
///
/// # Errors
///
/// The OS error when the path cannot be read or no longer resolves (a deleted program).
pub fn own_exe_realpath() -> io::Result<PathBuf> {
    std::fs::canonicalize(std::env::current_exe()?)
}

/// What an OS error of a process lookup says about the process: no such process, a refusal, or
/// something else. Only for errors of the lookup itself: a path that fails to resolve afterwards
/// is [`ProcError::Unreadable`] whatever its error number, because a deleted program is not a
/// missing process.
#[cfg(unix)]
fn error_of_io(e: &io::Error) -> ProcError {
    match e.raw_os_error() {
        Some(libc::ESRCH | libc::ENOENT) => ProcError::Gone,
        Some(libc::EPERM | libc::EACCES) => ProcError::Denied,
        _ => ProcError::Unreadable,
    }
}

#[cfg(test)]
mod tests;
