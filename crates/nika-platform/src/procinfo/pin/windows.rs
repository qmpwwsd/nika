//! Windows: a handle to the client process, opened at accept and kept with the connection.
//!
//! `GetNamedPipeClientProcessId` names the client, and a handle opened right after keeps that
//! id from being given to another process. Windows has no exec, so the program never changes,
//! but a client can hand the pipe to another process and exit: the pin then names a process that
//! is gone, and the program check fails. The start and the program are read from the handle,
//! never from the id again. This module compiles on every CI run but its tests run only on
//! Windows.

use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle};
use std::path::PathBuf;

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::System::Pipes::GetNamedPipeClientProcessId;
use ::windows::Win32::System::Threading::GetExitCodeProcess;

use super::io_error_of;
use crate::procinfo::windows::{error_of, executable_of_handle, start_of_handle};
use crate::procinfo::{ProcError, ProcStart, ProcessHandle};

/// The exit code a process that still runs reports (`STILL_ACTIVE`).
const STILL_ACTIVE: u32 = 259;

/// The process id of the client of the pipe instance `pipe`.
#[allow(
    unsafe_code,
    reason = "GetNamedPipeClientProcessId fills an integer this function owns"
)]
fn client_pid(pipe: HANDLE) -> io::Result<u32> {
    let mut pid = 0_u32;
    // SAFETY: `pipe` is a pipe handle that the caller keeps open, and `pid` is a live out pointer.
    unsafe { GetNamedPipeClientProcessId(pipe, &raw mut pid) }?;
    Ok(pid)
}

/// Whether the process `handle` is for still runs. A handle to an exited process stays valid,
/// so a read from it is no proof that the process is there. (A process that exits with the code
/// 259 reads as running; the program read from its handle is still its own.)
#[allow(
    unsafe_code,
    reason = "GetExitCodeProcess fills an integer this function owns"
)]
fn running(handle: HANDLE) -> Result<(), ProcError> {
    let mut code = 0_u32;
    // SAFETY: the handle is valid and was opened with the query right, and `code` is a live out
    // pointer.
    unsafe { GetExitCodeProcess(handle, &raw mut code) }.map_err(|e| error_of(&e))?;
    if code == STILL_ACTIVE {
        Ok(())
    } else {
        Err(ProcError::Gone)
    }
}

/// The client of one pipe connection, as the handle opened at accept holds it.
#[derive(Debug)]
pub(crate) struct Pin {
    pid: u32,
    process: ProcessHandle,
    start: Option<ProcStart>,
}

impl Pin {
    pub(crate) fn of_pipe(pipe: BorrowedHandle<'_>) -> io::Result<Self> {
        let pid = client_pid(HANDLE(pipe.as_raw_handle()))?;
        // A pid of 0 names no process.
        if pid == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let process = ProcessHandle::open(pid).map_err(io_error_of)?;
        let start = start_of_handle(process.raw()).ok();
        Ok(Self {
            pid,
            process,
            start,
        })
    }

    pub(crate) fn pid(&self) -> u32 {
        self.pid
    }

    pub(crate) fn start(&self) -> Option<ProcStart> {
        self.start
    }

    pub(crate) fn executable(&self) -> Result<PathBuf, ProcError> {
        running(self.process.raw())?;
        executable_of_handle(self.process.raw())
    }
}
