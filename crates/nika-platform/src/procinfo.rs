//! Facts about another process: when it started, which program it runs, which process started
//! it, whether it is gone.
//!
//! The host uses them to check who is on the other end of the channel: the pair (process id,
//! start time) names one process even when the OS reuses the id, and the program path shows
//! whether that process is nika. The parents (Unix) or the job (Windows) show which agent the
//! process belongs to.
//!
//! An exited process is [`ProcError::Gone`] on every OS, also while it is not yet reaped (a
//! zombie on Unix) or while a handle to it is still open (Windows).

use std::fmt;
use std::io;
use std::path::PathBuf;
#[cfg(any(windows, test))]
use std::time::Duration;

pub use nika_kernel::proc::ProcStart;

// The Linux parser is a pure function of bytes, so it is built for the tests of every OS.
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
mod pin;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use self::linux as sys;
#[cfg(target_os = "macos")]
use self::macos as sys;
pub use self::pin::PinnedPeer;
#[cfg(windows)]
use self::windows as sys;
#[cfg(windows)]
pub use self::windows::{JobHandle, ProcessHandle};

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

/// The id of the process that started `pid`, and when `pid` itself started, both from one read,
/// so they always describe the same process. A process with no parent has the parent id 0.
///
/// # Errors
///
/// As for [`start_time`].
#[cfg(unix)]
pub fn parent_and_start(pid: u32) -> Result<(u32, ProcStart), ProcError> {
    if pid == 0 {
        return Err(ProcError::Gone);
    }
    sys::parent_and_start(pid)
}

/// The parent of the process `pid`: its id and when the parent itself started. A process with no
/// parent gives the id 0 and the start 0.
///
/// The two are two reads, so the id can name another process by the second one. Such a process
/// started after its child, which a caller can check against the child's start.
///
/// # Errors
///
/// As for [`start_time`], for `pid` or for its parent.
#[cfg(unix)]
pub fn parent(pid: u32) -> Result<(u32, ProcStart), ProcError> {
    let (parent, _) = parent_and_start(pid)?;
    if parent == 0 {
        return Ok((0, ProcStart(0)));
    }
    let (_, start) = parent_and_start(parent)?;
    Ok((parent, start))
}

/// The current moment on the clock [`start_time`] reports, in its unit, so that a start can be
/// compared with a moment.
///
/// macOS reads the calendar clock (microseconds since the Unix epoch), which the kernel stamps a
/// process start with. Linux reads `CLOCK_BOOTTIME` in clock ticks, rounded down, as field 22 of
/// `/proc/<pid>/stat` counts. Windows reads the system time as a `FILETIME` value, the clock of a
/// process creation time. A clock that cannot be read gives 0, before every start, so a peer
/// compared with it is refused.
///
/// What a check `start <= moment` gets wrong, or does not catch:
///
/// - macOS and Windows: the clock is the calendar (UTC wall) clock. When it is set back, a process
///   that started within the step before the change seems to start in the future, and is refused
///   until it is restarted (it fails closed). A walk up a process tree also refuses a parent that
///   seems younger than its child, on the same clock: an older ancestor locks out a descendant
///   only when the ancestor's stamp is the later one, which takes a start within the backward
///   step before the change. That descendant is then refused until the ancestor is restarted.
/// - Linux: the clock counts in ticks of 10 ms, so a process that takes a reused id within the
///   tick the connection was accepted in passes.
/// - A start at or before the moment a connection was accepted shows that the id was not reused
///   after that moment, not between the connect and the accept. A Windows process handle pins an
///   id only from the moment it is opened, which is after the accept, and a Windows creation
///   stamp is coarse (up to a tick behind), so a process created just after the accept and before
///   that open can pass too. [`PinnedPeer`] takes what ties a connection to its process where the
///   OS has it (the macOS audit token, Linux `SO_PEERPIDFD`); macOS `LOCAL_PEERPID` has no such
///   tie.
#[must_use]
pub fn clock_now() -> ProcStart {
    sys::clock_now()
}

/// The moment `start` as Unix milliseconds, rounded down. `None` on Linux, where a start counts
/// ticks from boot, and on Windows for a moment before 1970.
#[must_use]
pub fn unix_ms(start: ProcStart) -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        Some(start.0 / 1000)
    }
    #[cfg(windows)]
    {
        start
            .0
            .checked_sub(UNIX_EPOCH_AS_FILETIME)
            .map(|steps| steps / 10_000)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = start;
        None
    }
}

/// 1970 as a `FILETIME` value.
#[cfg(any(windows, test))]
const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;

/// The `FILETIME` value (100 ns steps since 1601) of the moment `since_unix_epoch` after 1970.
/// `None` when it does not fit a `u64`.
#[cfg(any(windows, test))]
fn filetime_since_1601(since_unix_epoch: Duration) -> Option<u64> {
    u64::try_from(since_unix_epoch.as_nanos() / 100)
        .ok()?
        .checked_add(UNIX_EPOCH_AS_FILETIME)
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
