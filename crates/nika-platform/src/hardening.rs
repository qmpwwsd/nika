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
// The descriptor of the DACL is also the one the start of the host gives `CreateProcessW`
// (`process::windows`), and the tests of Windows ask it for thread ids (`testing::windows`).
#[cfg(windows)]
pub(crate) mod windows;
// What a DACL says is read from the bytes of its ACL by a pure function, which is built for the
// tests of every OS and for Windows.
#[cfg(any(windows, test))]
mod dacl;

/// What [`harden_host`] does to this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardeningPolicy {
    /// Nothing.
    None,
    /// Denies the user, on this process, the rights to use its memory (operate on it, read it,
    /// write it), to copy its handles, to start threads in it and to create a process from it as
    /// its parent, to suspend it, and to rewrite its DACL or take its ownership; and, on each of
    /// its threads, the rights to set its context, to suspend it and to rewrite its DACL or take
    /// its ownership. The user keeps the rights to ask what the process is and to wait for it.
    /// Windows only.
    WindowsDacl,
}

/// Why this process could not be hardened. It holds no text of the OS: the kind of the error and
/// its number, which is enough to find the cause and cannot carry a path or a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardeningError {
    /// The policy is not one of this OS.
    Unsupported,
    /// The OS refused a step.
    Os {
        /// What kind of error it was.
        kind: io::ErrorKind,
        /// The error number the OS gave (`raw_os_error`), when there is one. A number is not
        /// there when the failure was made by nika's own check, not by a call of the OS.
        code: Option<i32>,
    },
}

impl fmt::Display for HardeningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("this system has no such hardening"),
            Self::Os { kind, code: None } => {
                write!(f, "the system would not harden the process: {kind}")
            }
            Self::Os {
                kind,
                code: Some(code),
            } => write!(
                f,
                "the system would not harden the process: {kind} (code {code})"
            ),
        }
    }
}

impl std::error::Error for HardeningError {}

/// The error a failed step gives: its kind and its number, and nothing of the text of `error`.
///
/// On Windows the number is a Win32 error code. The steps that go through the `windows` crate
/// give one too: that crate hands an error of the Win32 facility back as its Win32 code, and any
/// other `HRESULT` as it is.
#[cfg(any(windows, test))]
fn os_error(error: &io::Error) -> HardeningError {
    HardeningError::Os {
        kind: error.kind(),
        code: error.raw_os_error(),
    }
}

/// Applies `policy` to this process. It is for the whole process and nothing in nika takes it
/// back, so a test applies it to a process of its own.
///
/// [`HardeningPolicy::WindowsDacl`] is a speed bump, not a boundary. It sets the DACL that the
/// start of the host (`spawn_detached`) gave the process and its first thread from the first
/// instruction, on the process and on every thread that exists now, so a host that was started
/// some other way gets it here, and one that was started by `spawn_detached` has the same DACL
/// already: an object that has it is left as it is (the DACL takes `WRITE_DAC` from the user, so
/// writing it again may be refused), which makes a second call `Ok` and changes nothing. It takes
/// the owner's implicit right to rewrite the DACL away, so a program of the user
/// can no longer undo it with its own rights; a privilege in the caller's token that skips the
/// DACL (the debug privilege, which the tests remove from their prober) still can.
///
/// Ways in stay open (E1.4 Task 11 records them in ADR 0023):
///
/// - Windows: a handle opened before the DACL was set keeps its rights. The host that
///   `spawn_detached` starts has the DACL before any program can open it, but a host started by
///   another program has none until this call, and a program of the user can open it first. A
///   thread made after this call takes the token's default DACL, which is not changed (the tests
///   measure that upgrade and `testing` holds it, but it is not applied: it would reach every
///   pipe and every other object the host makes).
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
        HardeningPolicy::WindowsDacl => windows::deny_user().map_err(|e| os_error(&e)),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_a_failed_step_keeps_its_kind_and_its_number() {
        let error = io::Error::from_raw_os_error(5);

        assert_eq!(
            os_error(&error),
            HardeningError::Os {
                kind: error.kind(),
                code: Some(5)
            }
        );
    }

    #[test]
    fn neg_an_error_that_no_call_made_has_a_kind_and_no_number() {
        let error = io::Error::other("the process has no DACL");

        assert_eq!(
            os_error(&error),
            HardeningError::Os {
                kind: io::ErrorKind::Other,
                code: None
            }
        );
    }

    #[test]
    fn pos_the_message_names_the_kind_and_the_number_and_nothing_of_the_os() {
        let with = HardeningError::Os {
            kind: io::ErrorKind::PermissionDenied,
            code: Some(5),
        };
        let without = HardeningError::Os {
            kind: io::ErrorKind::PermissionDenied,
            code: None,
        };

        assert_eq!(
            with.to_string(),
            "the system would not harden the process: permission denied (code 5)"
        );
        assert_eq!(
            without.to_string(),
            "the system would not harden the process: permission denied"
        );
    }
}
