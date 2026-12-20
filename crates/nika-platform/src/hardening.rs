//! Keeping the other processes of the host's user out of the host's memory and handles (S3).
//!
//! An agent is a program of the same user as the host, so the files and sockets are not enough:
//!
//! - Windows: [`HardeningPolicy::WindowsDacl`] puts a DACL on the host's own process.
//! - Linux: Yama (`ptrace_scope` of 1 or more) keeps a descendant from attaching, so the host
//!   stays dumpable and applies [`HardeningPolicy::None`] (owner's pick L2); [`yama_ptrace_scope`]
//!   tells the host when the setting is off.
//! - macOS: nothing yet, so [`HardeningPolicy::None`]; code signing comes later.

use std::fmt;
use std::io;

// The Linux parser is a pure function of bytes, so it is built for the tests of every OS.
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(windows)]
mod windows;

/// What [`harden_host`] does to this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardeningPolicy {
    /// Nothing.
    None,
    /// Denies the user, on this process, the rights to use its memory, to copy its handles and to
    /// start threads in it. Windows only.
    WindowsDacl,
}

/// Why this process could not be hardened. It holds no text of the OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardeningError {
    /// The policy is not one of this OS.
    Unsupported,
    /// The OS refused a step.
    Os(io::ErrorKind),
}

impl fmt::Display for HardeningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("this system has no such hardening"),
            Self::Os(kind) => write!(f, "the system would not harden the process: {kind}"),
        }
    }
}

impl std::error::Error for HardeningError {}

/// Applies `policy` to this process. It is for the whole process and nothing in nika takes it
/// back, so a test applies it to a process of its own.
///
/// [`HardeningPolicy::WindowsDacl`] is a speed bump, not a boundary: the user owns the process and
/// may rewrite its DACL again.
///
/// Two ways in stay open, whatever the policy (ADR 0023 records them):
///
/// - Windows: a handle opened before this call keeps its rights. `nika status` starts the host, so
///   a program of the user can start it that way and open it first.
/// - Linux: Yama at 1 lets an ancestor attach. The processes that started the host, the ones that
///   ran `nika status` among them, are its ancestors until that command ends, and longer when one
///   of them is a child subreaper.
///
/// # Errors
///
/// [`HardeningError::Unsupported`] for a policy of another OS, [`HardeningError::Os`] when the OS
/// refuses a step. The process is then not to be trusted as hardened.
pub fn harden_host(policy: HardeningPolicy) -> Result<(), HardeningError> {
    match policy {
        HardeningPolicy::None => Ok(()),
        #[cfg(windows)]
        HardeningPolicy::WindowsDacl => {
            windows::deny_user().map_err(|e| HardeningError::Os(e.kind()))
        }
        #[cfg(not(windows))]
        HardeningPolicy::WindowsDacl => Err(HardeningError::Unsupported),
    }
}

/// The kernel's Yama `ptrace_scope` on Linux: 0 lets a process of the user attach to any other of
/// that user, 1 or more lets it attach to its own descendants only, or to none. `None` when the
/// setting is absent or cannot be read, and on every other OS.
#[must_use]
pub fn yama_ptrace_scope() -> Option<u8> {
    #[cfg(target_os = "linux")]
    {
        linux::ptrace_scope()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}
