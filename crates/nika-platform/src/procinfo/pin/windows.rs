//! Windows: a handle to the client process, opened at accept and kept with the connection.
//!
//! `GetNamedPipeClientProcessId` names the client, and the handle opened right after keeps that
//! id from being given to another process from the open on. A reuse of the id between the two
//! calls is not ruled out; a process that started after the accept is refused, and the rest is in
//! the S17 residual (owner R-34). Windows has no exec, so the program never changes,
//! but a client can hand the pipe to another process and exit: the pin then names a process that
//! is gone, and the program check fails. The start and the program are read from the handle,
//! never from the id again. This module compiles on every CI run but its tests run only on
//! Windows.

use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle};
use std::path::PathBuf;

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::System::Pipes::GetNamedPipeClientProcessId;

use super::{io_error_of, not_started_after};
use crate::procinfo::windows::{executable_of_handle, running, start_of_handle};
use crate::procinfo::{ProcError, ProcStart, ProcessHandle};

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

/// The client of one pipe connection, as the handle opened at accept holds it.
#[derive(Debug)]
pub(crate) struct Pin {
    pid: u32,
    process: ProcessHandle,
    start: Option<ProcStart>,
}

impl Pin {
    pub(crate) fn of_pipe(pipe: BorrowedHandle<'_>, accepted: ProcStart) -> io::Result<Self> {
        let pid = client_pid(HANDLE(pipe.as_raw_handle()))?;
        // A pid of 0 names no process.
        if pid == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let process = ProcessHandle::open_waitable(pid).map_err(io_error_of)?;
        let start = start_of_handle(process.raw()).ok();
        if start.is_some_and(|start| !not_started_after(start, accepted)) {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        Ok(Self {
            pid,
            process,
            start,
        })
    }

    pub(crate) fn pid(&self) -> u32 {
        self.pid
    }

    pub(crate) fn process(&self) -> &ProcessHandle {
        &self.process
    }

    pub(crate) fn start(&self) -> Option<ProcStart> {
        self.start
    }

    pub(crate) fn executable(&self) -> Result<PathBuf, ProcError> {
        running(self.process.raw())?;
        executable_of_handle(self.process.raw())
    }
}
