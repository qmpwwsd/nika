//! Windows: `OpenProcess` with query and wait rights, `GetProcessTimes` for the start time,
//! `QueryFullProcessImageNameW` for the program, job objects for what belongs to an agent.
//!
//! A process that has exited is gone even while a handle to it is open, and std's `Child` keeps
//! one open after `wait()`. So `OpenProcess` succeeding does not mean the process runs: the
//! handle is waited on with no timeout, and a handle that is signalled belongs to a process that
//! has exited.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use ::windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use ::windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
};
use ::windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
};
use ::windows::core::{BOOL, Owned, PCWSTR, PWSTR};

use super::{ProcError, ProcStart, filetime_since_1601};
mod terminate;

/// The longest path Windows allows, in UTF-16 units, with the terminating NUL.
const PATH_UNITS: usize = 32_768;

/// What an OS error of a process call says about the process. `OpenProcess` answers
/// `ERROR_INVALID_PARAMETER` for an id that names no process.
pub(super) fn error_of(e: &::windows::core::Error) -> ProcError {
    if e.code() == ERROR_INVALID_PARAMETER.to_hresult() {
        ProcError::Gone
    } else if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
        ProcError::Denied
    } else {
        ProcError::Unreadable
    }
}

/// The creation time as one number: the high half and the low half of the `FILETIME`.
fn filetime_to_u64(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// Whether the process `handle` is for still runs. `handle` needs the right to wait: the handle
/// of an exited process stays valid and is signalled.
#[allow(
    unsafe_code,
    reason = "WaitForSingleObject takes a handle and a time and returns a plain value"
)]
pub(super) fn running(handle: HANDLE) -> Result<(), ProcError> {
    // SAFETY: the handle is valid, was opened with the right to wait, and a wait of 0 ms only
    // asks whether it is signalled.
    let waited = unsafe { WaitForSingleObject(handle, 0) };
    if waited == WAIT_OBJECT_0 {
        Err(ProcError::Gone)
    } else if waited == WAIT_TIMEOUT {
        Ok(())
    } else {
        Err(ProcError::Unreadable)
    }
}

/// A handle to a process that is still running, closed when dropped.
#[allow(
    unsafe_code,
    reason = "OpenProcess takes plain values and returns a handle"
)]
fn open_running(pid: u32) -> Result<Owned<HANDLE>, ProcError> {
    // SAFETY: `OpenProcess` takes plain values and returns a new handle or an error.
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }
    .map_err(|e| error_of(&e))?;
    // SAFETY: the handle is new and owned only here; `Owned` closes it on every path out.
    let handle = unsafe { Owned::new(handle) };
    running(*handle)?;
    Ok(handle)
}

/// When the process `handle` is for was created. `handle` needs the query right.
#[allow(
    unsafe_code,
    reason = "GetProcessTimes fills four caller-owned FILETIME values"
)]
pub(super) fn start_of_handle(handle: HANDLE) -> Result<ProcStart, ProcError> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: the handle is valid and was opened with the query right, and the four out
    // pointers are live for the call.
    unsafe {
        GetProcessTimes(
            handle,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .map_err(|e| error_of(&e))?;
    Ok(ProcStart(filetime_to_u64(created)))
}

/// The real path of the program the process `handle` is for runs. `handle` needs the query right.
#[allow(
    unsafe_code,
    reason = "QueryFullProcessImageNameW fills a caller-owned UTF-16 buffer"
)]
pub(super) fn executable_of_handle(handle: HANDLE) -> Result<PathBuf, ProcError> {
    let mut buf = vec![0_u16; PATH_UNITS];
    let mut len = u32::try_from(buf.len()).map_err(|_| ProcError::Unreadable)?;
    // SAFETY: the handle is valid and was opened with the query right; `buf` is writable for
    // `len` UTF-16 units, and `len` is a live in/out pointer.
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .map_err(|e| error_of(&e))?;
    let written = buf.get(..len as usize).ok_or(ProcError::Unreadable)?;
    // A path that does not resolve is a deleted program, not a missing process.
    std::fs::canonicalize(OsString::from_wide(written)).map_err(|_| ProcError::Unreadable)
}

/// See [`crate::procinfo::start_time`].
pub(super) fn start_time(pid: u32) -> Result<ProcStart, ProcError> {
    let handle = open_running(pid)?;
    start_of_handle(*handle)
}

/// See [`crate::procinfo::executable`].
pub(super) fn executable(pid: u32) -> Result<PathBuf, ProcError> {
    let handle = open_running(pid)?;
    executable_of_handle(*handle)
}

/// See [`crate::procinfo::clock_now`]. std reads the precise system time, on the clock of a
/// process creation time, which the OS stamps with the coarse one (up to a tick behind).
pub(super) fn clock_now() -> ProcStart {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(filetime_since_1601);
    ProcStart(now.unwrap_or(0))
}

/// Takes ownership of a handle the OS just gave.
#[allow(
    unsafe_code,
    reason = "an owned handle is made from the raw handle a Win32 call returned"
)]
fn own(handle: HANDLE) -> OwnedHandle {
    // SAFETY: `handle` was returned by a successful call a moment ago, is valid, and nothing else
    // owns or closes it.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

/// A handle to one process, closed when dropped. While it is open, Windows does not give the
/// process's id to another process, so the id stands for this process.
#[derive(Debug)]
pub struct ProcessHandle(OwnedHandle);

impl ProcessHandle {
    /// Opens the process `pid` with the right to query it, which is all that reading its start
    /// and its program and asking whether a job holds it need.
    ///
    /// # Errors
    ///
    /// [`ProcError::Gone`] when the id names no process, [`ProcError::Denied`] when the OS
    /// refuses, [`ProcError::Unreadable`] for any other failure.
    #[allow(
        unsafe_code,
        reason = "OpenProcess takes plain values and returns a handle"
    )]
    pub fn open(pid: u32) -> Result<Self, ProcError> {
        // SAFETY: `OpenProcess` takes plain values and returns a new handle or an error.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map_err(|e| error_of(&e))?;
        Ok(Self(own(handle)))
    }

    /// Like [`ProcessHandle::open`], with the right to wait on the handle too, which shows
    /// whether the process still runs.
    #[allow(
        unsafe_code,
        reason = "OpenProcess takes plain values and returns a handle"
    )]
    pub(crate) fn open_waitable(pid: u32) -> Result<Self, ProcError> {
        // SAFETY: `OpenProcess` takes plain values and returns a new handle or an error.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
        }
        .map_err(|e| error_of(&e))?;
        Ok(Self(own(handle)))
    }

    /// Another handle to the process `handle` is for, with the same rights. From the handle of a
    /// `std::process::Child` it can also be assigned to a job.
    ///
    /// # Errors
    ///
    /// The error of the OS when the handle cannot be duplicated.
    pub fn duplicate(handle: BorrowedHandle<'_>) -> io::Result<Self> {
        handle.try_clone_to_owned().map(Self)
    }

    /// The handle, for the calls that take a `HANDLE`.
    pub(crate) fn raw(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

/// A job object, closed when dropped: Windows's group of a process and everything it starts.
/// nika puts each agent's first process in one, so a process that asks for something is traced
/// to its agent however many processes are in between.
#[derive(Debug)]
pub struct JobHandle(OwnedHandle);

impl JobHandle {
    /// Makes a job with no limits. So no process in it can start one outside it: neither
    /// `JOB_OBJECT_LIMIT_BREAKAWAY_OK` nor `JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK` is set. A
    /// process that a service starts on request (WMI, the task scheduler) is not in the job.
    ///
    /// # Errors
    ///
    /// The error of the OS when the job cannot be made.
    #[allow(
        unsafe_code,
        reason = "CreateJobObjectW takes a null name and null attributes"
    )]
    pub fn create() -> io::Result<Self> {
        // SAFETY: no pointer is passed but two nulls.
        let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }?;
        Ok(Self(own(job)))
    }

    /// Puts `process` in the job. What it starts from now on is in the job too.
    ///
    /// # Errors
    ///
    /// The error of the OS: `PermissionDenied` for a handle without the rights to set a quota
    /// and to terminate, which [`ProcessHandle::open`] does not ask for.
    #[allow(unsafe_code, reason = "AssignProcessToJobObject takes two handles")]
    pub fn assign(&self, process: &ProcessHandle) -> io::Result<()> {
        // SAFETY: both handles are owned by their wrappers and open for the call.
        unsafe { AssignProcessToJobObject(self.raw(), process.raw()) }?;
        Ok(())
    }

    /// Makes the OS end every process in the job when its last handle closes
    /// (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), and sets no other limit. The host's own job is one:
    /// what the host started does not outlive it. So is each agent's: what an agent started does
    /// not outlive the host's hold on its job.
    ///
    /// # Errors
    ///
    /// The error of the OS when it refuses the limit.
    #[allow(
        unsafe_code,
        reason = "SetInformationJobObject reads a structure this function owns"
    )]
    pub fn set_kill_on_close(&self) -> io::Result<()> {
        use std::ffi::c_void;
        use std::mem::size_of;

        use ::windows::Win32::System::JobObjects::{
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };

        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|_| io::Error::other("limits too large"))?;
        // SAFETY: the handle is open for the call, and `limits` is readable for `size` bytes, the
        // size of the structure of its class.
        unsafe {
            SetInformationJobObject(
                self.raw(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast::<c_void>(),
                size,
            )
        }?;
        Ok(())
    }

    /// Whether `process` is in this job, itself or through the process that started it.
    ///
    /// # Errors
    ///
    /// The error of the OS when it cannot tell.
    #[allow(unsafe_code, reason = "IsProcessInJob fills a BOOL this function owns")]
    pub fn contains(&self, process: &ProcessHandle) -> io::Result<bool> {
        let mut contained = BOOL(0);
        // SAFETY: both handles are open for the call, and `contained` is a live out pointer.
        unsafe { IsProcessInJob(process.raw(), Some(self.raw()), &raw mut contained) }?;
        Ok(contained.as_bool())
    }

    /// The limit flags of the job, read back from the OS.
    #[cfg(test)]
    #[allow(
        unsafe_code,
        reason = "QueryInformationJobObject fills a structure this function owns"
    )]
    pub(super) fn limit_flags(&self) -> io::Result<u32> {
        use std::ffi::c_void;
        use std::mem::size_of;

        use ::windows::Win32::System::JobObjects::{
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            QueryInformationJobObject,
        };

        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|_| io::Error::other("limits too large"))?;
        // SAFETY: the handle is open for the call, and `limits` is writable for `size` bytes, the
        // size passed for its class.
        unsafe {
            QueryInformationJobObject(
                Some(self.raw()),
                JobObjectExtendedLimitInformation,
                (&raw mut limits).cast::<c_void>(),
                size,
                None,
            )
        }?;
        Ok(limits.BasicLimitInformation.LimitFlags.0)
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

#[cfg(test)]
mod tests {
    use ::windows::Win32::Foundation::FILETIME;
    use ::windows::Win32::System::JobObjects::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

    use super::{JobHandle, filetime_to_u64};

    #[test]
    fn pos_kill_on_close_is_the_one_limit_the_setter_sets() {
        let job = JobHandle::create().unwrap();
        assert_eq!(job.limit_flags().unwrap(), 0);

        job.set_kill_on_close().unwrap();

        // Breakaway stays refused: it is not among the flags.
        assert_eq!(
            job.limit_flags().unwrap(),
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE.0
        );
    }

    #[test]
    fn pos_filetime_halves_make_one_number() {
        let time = FILETIME {
            dwLowDateTime: 0x89AB_CDEF,
            dwHighDateTime: 0x0123_4567,
        };
        assert_eq!(filetime_to_u64(time), 0x0123_4567_89AB_CDEF);
    }

    #[test]
    fn neg_filetime_halves_do_not_mix() {
        let low_only = FILETIME {
            dwLowDateTime: u32::MAX,
            dwHighDateTime: 0,
        };
        let high_only = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: u32::MAX,
        };
        assert_eq!(filetime_to_u64(low_only), u64::from(u32::MAX));
        assert_eq!(filetime_to_u64(high_only), u64::from(u32::MAX) << 32);
    }
}
