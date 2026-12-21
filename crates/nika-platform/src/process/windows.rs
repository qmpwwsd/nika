//! The Windows detached start, through `CreateProcessW` itself.
//!
//! std starts a process with `bInheritHandles = TRUE`, so the child gets every inheritable handle
//! of the caller, the pipe of its output among them: a host would hold that pipe open for as long
//! as it runs, and whatever reads it would wait as long. std's ways to stop this are unstable
//! (`CommandExt::inherit_handles` and `ProcThreadAttributeList`), so nika makes the call itself,
//! with `bInheritHandles = FALSE`.
//!
//! The call also carries the DACL of the host (S3, Task 13): the process attributes give the new
//! process its DACL and the thread attributes give its first thread its own, so no handle opened
//! between the start and the host's own `harden_host` has a right the DACL denies. The entries are
//! built by `hardening::windows::Descriptor`, the same function `harden_host` uses.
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
use std::ptr;

use ::windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use ::windows::Win32::Security::SECURITY_ATTRIBUTES;
#[cfg(any(test, feature = "test-fakes"))]
use ::windows::Win32::System::Threading::CREATE_SUSPENDED;
use ::windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_UNICODE_ENVIRONMENT,
    CreateProcessW, DETACHED_PROCESS, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW,
};
use ::windows::core::{PCWSTR, PWSTR};

use super::command_line::{command_line, env_block};
use crate::hardening::windows::{Descriptor, Target};

/// The DACLs of a started host: one for the process and one for its first thread.
struct Descriptors {
    process: Descriptor,
    thread: Descriptor,
}

impl Descriptors {
    fn new() -> io::Result<Self> {
        Ok(Self {
            process: Descriptor::new(Target::Process)?,
            thread: Descriptor::new(Target::Thread)?,
        })
    }
}

/// The new process and its first thread, as `CreateProcessW` gave them. The start closes them at
/// once, so the caller keeps no handle to the host; only a test keeps them, to end its process.
pub(crate) struct Started {
    /// The process.
    pub(crate) process: OwnedHandle,
    /// Its first thread.
    pub(crate) thread: OwnedHandle,
}

/// Starts `exe` with `args` and exactly the variables `vars`, and does not wait for it: with no
/// console, in a process group of its own, outside the caller's job when the job allows that, with
/// no handle of the caller, and with the DACL of the host on the process and on its first thread.
/// Its standard handles are left unset.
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
    // Built once: the second call below, after a refused breakaway, uses the same two.
    let descriptors = Descriptors::new()?;

    let flags = detached();
    let started = match create(
        &program,
        &line,
        &env,
        flags | CREATE_BREAKAWAY_FROM_JOB,
        Some(&descriptors),
    ) {
        // The job the caller runs in does not allow a breakaway: the OS refuses the start.
        Err(e) if e.raw_os_error() == i32::try_from(ERROR_ACCESS_DENIED.0).ok() => {
            create(&program, &line, &env, flags, Some(&descriptors))?
        }
        result => result?,
    };
    let Started { process, thread } = started;
    drop(process);
    drop(thread);
    Ok(())
}

/// The flags of a host: no console, a process group of its own, a Unicode environment.
fn detached() -> PROCESS_CREATION_FLAGS {
    DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_UNICODE_ENVIRONMENT
}

/// Starts the program `program` with the command line `line` (both NUL-terminated UTF-16)
/// suspended, as the host is started, with the DACL of the host or with none, and never lets it
/// run: the process has not executed one instruction in user mode, so a test that opens it asks
/// what a program could open before the host's own first line. The caller ends it
/// (`TerminateProcess`) and never resumes it, and picks a program that does no harm if it ran: the
/// test binary itself would run every test again.
///
/// # Errors
///
/// The error of the call, or of making the descriptor.
#[cfg(any(test, feature = "test-fakes"))]
pub(crate) fn start_suspended(
    program: &[u16],
    line: &[u16],
    with_descriptor: bool,
) -> io::Result<Started> {
    let env = env_block(&[])?;
    let descriptors = with_descriptor.then(Descriptors::new).transpose()?;
    create(
        program,
        line,
        &env,
        detached() | CREATE_SUSPENDED,
        descriptors.as_ref(),
    )
}

/// One `CreateProcessW` call of the program `program`, with the command line `line` and the
/// environment block `env`, that inherits no handle. With `descriptors` the new process and its
/// first thread have their DACLs from the first instant, and the handles come back to the caller
/// open.
#[allow(
    unsafe_code,
    reason = "CreateProcessW takes raw pointers, and the two handles it gives are owned here"
)]
fn create(
    program: &[u16],
    line: &[u16],
    env: &[u16],
    flags: PROCESS_CREATION_FLAGS,
    descriptors: Option<&Descriptors>,
) -> io::Result<Started> {
    // The call may write to the command line, so each call has a copy of its own.
    let mut line = line.to_vec();
    let startup = STARTUPINFOW {
        cb: u32::try_from(size_of::<STARTUPINFOW>())
            .map_err(|_| io::Error::other("startup information too large"))?,
        ..STARTUPINFOW::default()
    };
    // The attributes point into the descriptors, which the caller keeps for the call.
    let attributes: Option<(SECURITY_ATTRIBUTES, SECURITY_ATTRIBUTES)> = descriptors
        .map(|d| Ok::<_, io::Error>((d.process.attributes()?, d.thread.attributes()?)))
        .transpose()?;
    let (process_attributes, thread_attributes) = match &attributes {
        Some((process, thread)) => (Some(ptr::from_ref(process)), Some(ptr::from_ref(thread))),
        None => (None, None),
    };
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: `program` and `line` are NUL-terminated UTF-16, `line` is writable, `env` is a
    // UTF-16 environment block ended by two NULs, as `CREATE_UNICODE_ENVIRONMENT` says, `startup`
    // has its size set and no handle or pointer in it, and `process` is a live out pointer. The
    // attributes, when there are any, name descriptors that live past the call and do not allow
    // the handles to be inherited. All of them live past the call. No current folder is passed.
    unsafe {
        CreateProcessW(
            PCWSTR(program.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            process_attributes,
            thread_attributes,
            false,
            flags,
            Some(env.as_ptr().cast::<c_void>()),
            PCWSTR::null(),
            &raw const startup,
            &raw mut process,
        )
    }?;
    Ok(Started {
        // SAFETY: the call succeeded, so this is a new, open handle that nothing else owns or
        // closes.
        process: unsafe { OwnedHandle::from_raw_handle(process.hProcess.0) },
        // SAFETY: as for the process handle above.
        thread: unsafe { OwnedHandle::from_raw_handle(process.hThread.0) },
    })
}

/// `text` as UTF-16, with no end.
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().collect()
}
