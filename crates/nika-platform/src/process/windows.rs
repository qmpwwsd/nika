//! The Windows detached start, through `CreateProcessW` itself.
//!
//! std starts a process with `bInheritHandles = TRUE`, so the child gets every inheritable handle
//! of the caller, the pipe of its output among them: a host would hold that pipe open for as long
//! as it runs, and whatever reads it would wait as long. std's ways to stop this are unstable
//! (`CommandExt::inherit_handles` and `ProcThreadAttributeList`), so nika makes the call itself,
//! with `bInheritHandles = FALSE`.
//!
//! Compiled on Windows only. The rules for the command line and the environment block are in
//! `command_line`, which every OS tests.

use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::iter;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;

use ::windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use ::windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_UNICODE_ENVIRONMENT,
    CreateProcessW, DETACHED_PROCESS, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW,
};
use ::windows::core::{PCWSTR, PWSTR};

use super::command_line::{command_line, env_block};

/// Starts `exe` with `args` and exactly the variables `vars`, and does not wait for it: with no
/// console, in a process group of its own, outside the caller's job when the job allows that, and
/// with no handle of the caller. Its standard handles are left unset.
pub(super) fn start_detached(
    exe: &Path,
    args: &[&str],
    vars: &[(&str, OsString)],
) -> io::Result<()> {
    let exe = wide(exe.as_os_str());
    let args: Vec<Vec<u16>> = args.iter().map(|arg| wide(OsStr::new(arg))).collect();
    let vars: Vec<(Vec<u16>, Vec<u16>)> = vars
        .iter()
        .map(|(name, value)| (wide(OsStr::new(name)), wide(value)))
        .collect();
    let line = command_line(&exe, &args)?;
    let env = env_block(&vars)?;
    // `command_line` has refused a NUL inside the name.
    let program: Vec<u16> = exe.into_iter().chain(iter::once(0)).collect();

    let detached = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT;
    match create(&program, &line, &env, detached | CREATE_BREAKAWAY_FROM_JOB) {
        // The job the caller runs in does not allow a breakaway: the OS refuses the start.
        Err(e) if e.raw_os_error() == i32::try_from(ERROR_ACCESS_DENIED.0).ok() => {
            create(&program, &line, &env, detached)
        }
        result => result,
    }
}

/// One `CreateProcessW` call of the program `program`, with the command line `line` and the
/// environment block `env`, that inherits no handle. The handles of the new process and of its
/// first thread are closed at once, which does not end it.
#[allow(
    unsafe_code,
    reason = "CreateProcessW takes raw pointers, and the two handles it gives are owned here"
)]
fn create(
    program: &[u16],
    line: &[u16],
    env: &[u16],
    flags: PROCESS_CREATION_FLAGS,
) -> io::Result<()> {
    // The call may write to the command line, so each call has a copy of its own.
    let mut line = line.to_vec();
    let startup = STARTUPINFOW {
        cb: u32::try_from(size_of::<STARTUPINFOW>())
            .map_err(|_| io::Error::other("startup information too large"))?,
        ..STARTUPINFOW::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: `program` and `line` are NUL-terminated UTF-16, `line` is writable, `env` is a
    // UTF-16 environment block ended by two NULs, as `CREATE_UNICODE_ENVIRONMENT` says, `startup`
    // has its size set and no handle or pointer in it, and `process` is a live out pointer. All
    // of them live past the call. No security attributes and no current folder are passed.
    unsafe {
        CreateProcessW(
            PCWSTR(program.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            flags,
            Some(env.as_ptr().cast::<c_void>()),
            PCWSTR::null(),
            &raw const startup,
            &raw mut process,
        )
    }?;
    // SAFETY: the call succeeded, so this is a new, open handle that nothing else owns or closes.
    drop(unsafe { OwnedHandle::from_raw_handle(process.hProcess.0) });
    // SAFETY: as for the process handle above.
    drop(unsafe { OwnedHandle::from_raw_handle(process.hThread.0) });
    Ok(())
}

/// `text` as UTF-16, with no end.
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().collect()
}
