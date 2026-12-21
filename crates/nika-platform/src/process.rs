//! Starting a process that outlives the one that started it: the host, started by the CLI.

use std::ffi::OsString;
use std::io;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::Path;
#[cfg(unix)]
use std::process::{Command, Stdio};

#[cfg(windows)]
use windows::start_detached;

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
/// programs need to load and to find the user's folders, the `PATH`, Claude's config folder and
/// nika's own folders. Everything else in the caller's shell, a token or a key among it, stays
/// out of the host's environment.
#[cfg(windows)]
pub const HOST_ENV_KEEP: &[&str] = WINDOWS_ENV_KEEP;

/// The Windows list, apart from [`HOST_ENV_KEEP`] so that every OS can test it.
#[cfg(any(windows, test))]
const WINDOWS_ENV_KEEP: &[&str] = &[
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
    "CLAUDE_CONFIG_DIR",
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
/// does not reach it. It holds no file, pipe or handle of the caller, so a reader of the caller's
/// output sees it end when the caller does. It runs through a fixed argument list, never through
/// a shell (rule 3).
///
/// Unix: the child's stdin, stdout and stderr are the null device, and it leads a session of its
/// own (`setsid`), so it has no controlling terminal and no signal sent to the caller's process
/// group or session reaches it. Windows: it has no console and its standard handles are left
/// unset, it is in a process group of its own, and it leaves the job of the caller (a job that
/// does not allow that is run in anyway: the child then stays in the job). There `exe` is a path
/// to a program, not looked for on `PATH`, and not a batch file.
///
/// The child is not waited for, so a caller that outlives it holds an exited child's entry in
/// the process table until it ends itself; the CLI, which ends at once, does not.
///
/// # Errors
///
/// The error of the OS when the program cannot be started, `NotFound` for a missing one.
pub fn spawn_detached(exe: &Path, args: &[&str], keep_env: &[&str]) -> io::Result<()> {
    let vars: Vec<(&str, OsString)> = keep_env
        .iter()
        .filter_map(|name| std::env::var_os(name).map(|value| (*name, value)))
        .collect();
    start_detached(exe, args, &vars)
}

/// Starts `exe` with `args` and exactly the variables `vars`, detached.
#[cfg(unix)]
fn start_detached(exe: &Path, args: &[&str], vars: &[(&str, OsString)]) -> io::Result<()> {
    let mut command = Command::new(exe);
    command
        .args(args)
        .env_clear()
        .envs(vars.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach_session(&mut command);
    // Dropping the child neither kills nor waits for it.
    command.spawn().map(drop)
}

/// Makes `command` start a new session in the child and keep none of the caller's descriptors,
/// both between `fork` and `exec`.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "Command::pre_exec is unsafe: the closure runs between fork and exec"
)]
fn detach_session(command: &mut Command) {
    // Read here, in the parent: the closure may call only async-signal-safe functions.
    let bound = descriptor_bound();
    // SAFETY: the closure calls only `setsid` and `close_on_exec_above_stdio`, which are
    // async-signal-safe, and builds an error from `errno` (a plain integer, no allocation); it
    // touches no memory of the parent and takes no lock, which is all a forked child of a
    // multi-threaded process may rely on.
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            close_on_exec_above_stdio(bound);
            Ok(())
        });
    }
}

/// The number below which this process's descriptors are, at most [`MAX_DESCRIPTOR_BOUND`].
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "getdtablesize is the call that gives the size of the descriptor table"
)]
fn descriptor_bound() -> libc::c_int {
    // SAFETY: `getdtablesize` takes no argument and reads only this process's limit.
    unsafe { libc::getdtablesize() }.min(MAX_DESCRIPTOR_BOUND)
}

/// The most descriptors the child marks one by one: a limit can be set to millions.
#[cfg(unix)]
const MAX_DESCRIPTOR_BOUND: libc::c_int = 65_536;

/// Marks every descriptor above the standard three close-on-exec, so the program the child
/// becomes starts with none of the caller's. It makes system calls only and allocates nothing,
/// so it may run between `fork` and `exec`.
///
/// The descriptors are marked, not closed: the standard library tells the parent that the program
/// could not be started through a pipe of its own, which is one of these and must stay open until
/// `exec` closes it.
///
/// Linux marks them all with one `close_range` call. Where that is not there (a kernel before
/// 5.11) and on the other systems, the numbers below `bound` are marked one by one.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "close_range and fcntl are the calls that set the close-on-exec flag of a descriptor"
)]
fn close_on_exec_above_stdio(bound: libc::c_int) {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: `close_range` takes three integers. It is called by its number, as older C
        // libraries have no function for it.
        let done = unsafe {
            libc::syscall(
                libc::SYS_close_range,
                3_u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            )
        };
        if done == 0 {
            return;
        }
    }
    for fd in 3..bound {
        // SAFETY: `fcntl(F_SETFD)` takes integers only; a number that names no open descriptor
        // gives an error and changes nothing.
        let _ = unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
}

#[cfg(any(windows, test))]
mod command_line;
#[cfg(test)]
mod tests;
// `testing::windows` starts a suspended host through it (S3, Task 13).
#[cfg(windows)]
pub(crate) mod windows;
