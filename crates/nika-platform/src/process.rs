//! Starting a process that outlives the one that started it: the host, started by the CLI.

use std::io;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// The names of the environment variables a started host keeps (Unix): the ones a program needs
/// to find its way around as the user (`PATH`, `HOME`, the user's name, the locale, the temp
/// folder, Claude's config folder) and nika's own folders. Everything else in the caller's shell,
/// a token or a key among it, stays out of the host's environment.
#[cfg(unix)]
pub const HOST_ENV_KEEP: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "CLAUDE_CONFIG_DIR",
    "NIKA_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
];

/// The names of the environment variables a started host keeps (Windows): the ones Windows
/// programs need to load and to find the user's folders, the `PATH` and nika's own folders.
/// Everything else in the caller's shell, a token or a key among it, stays out of the host's
/// environment.
#[cfg(windows)]
pub const HOST_ENV_KEEP: &[&str] = &[
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "USERNAME",
    "PATH",
    "NIKA_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
];

/// Starts `exe` with `args` as a process of its own that outlives this one, and does not wait for
/// it.
///
/// The child gets an empty environment plus the variables named in `keep_env` that are set here,
/// with the values they have (the values are never logged), so a secret in the caller's shell
/// does not reach it. Its stdin, stdout and stderr are the null device. It runs through a fixed
/// argument list, never through a shell (rule 3).
///
/// Unix: the child leads a session of its own (`setsid`), so it has no controlling terminal and
/// no signal sent to the caller's process group or session reaches it. Windows: it has no
/// console and is in a process group of its own, and it leaves the job of the caller (a job that
/// does not allow that is run in anyway: the child then stays in the job).
///
/// The child is not waited for, so a caller that outlives it holds an exited child's entry in
/// the process table until it ends itself; the CLI, which ends at once, does not.
///
/// # Errors
///
/// The error of the OS when the program cannot be started, `NotFound` for a missing one.
pub fn spawn_detached(exe: &Path, args: &[&str], keep_env: &[&str]) -> io::Result<()> {
    let mut command = Command::new(exe);
    command
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for name in keep_env {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    start_detached(&mut command)
}

/// Makes `command` a detached start and runs it.
#[cfg(unix)]
fn start_detached(command: &mut Command) -> io::Result<()> {
    detach_session(command);
    // Dropping the child neither kills nor waits for it.
    command.spawn().map(drop)
}

/// Makes `command` start a new session in the child, between `fork` and `exec`.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "Command::pre_exec is unsafe: the closure runs between fork and exec"
)]
fn detach_session(command: &mut Command) {
    // SAFETY: the closure calls only `setsid`, which is async-signal-safe, and builds an error
    // from `errno` (a plain integer, no allocation); it touches no memory of the parent and
    // takes no lock, which is all a forked child of a multi-threaded process may rely on.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
}

/// Runs `command` detached, first leaving the caller's job and, when the job forbids that, once
/// more without leaving it.
#[cfg(windows)]
fn start_detached(command: &mut Command) -> io::Result<()> {
    use std::os::windows::process::CommandExt;

    use ::windows::Win32::Foundation::ERROR_ACCESS_DENIED;
    use ::windows::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
    };

    let detached = DETACHED_PROCESS.0 | CREATE_NEW_PROCESS_GROUP.0;
    match command
        .creation_flags(detached | CREATE_BREAKAWAY_FROM_JOB.0)
        .spawn()
    {
        Ok(child) => {
            drop(child);
            Ok(())
        }
        // The job the caller runs in does not allow a breakaway: the OS refuses the start.
        Err(e) if e.raw_os_error() == i32::try_from(ERROR_ACCESS_DENIED.0).ok() => {
            command.creation_flags(detached).spawn().map(drop)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
