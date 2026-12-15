//! Windows: `OpenProcess` with query and wait rights, `GetProcessTimes` for the start time,
//! `QueryFullProcessImageNameW` for the program.
//!
//! A process that has exited is gone even while a handle to it is open, and std's `Child` keeps
//! one open after `wait()`. So `OpenProcess` succeeding does not mean the process runs: the
//! handle is waited on with no timeout, and a handle that is signalled belongs to a process that
//! has exited.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use ::windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use ::windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
};
use ::windows::core::{Owned, PWSTR};

use super::{ProcError, ProcStart};

/// The longest path Windows allows, in UTF-16 units, with the terminating NUL.
const PATH_UNITS: usize = 32_768;

/// What an OS error of a process call says about the process. `OpenProcess` answers
/// `ERROR_INVALID_PARAMETER` for an id that names no process.
fn error_of(e: &::windows::core::Error) -> ProcError {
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

/// A handle to a process that is still running, closed when dropped.
///
/// The right to wait on the handle is what shows that the process has exited: the handle of an
/// exited process is signalled.
#[allow(
    unsafe_code,
    reason = "OpenProcess and WaitForSingleObject take and return plain values and a handle"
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
    // SAFETY: the handle is valid, was opened with the right to wait, and a wait of 0 ms only
    // asks whether it is signalled.
    let waited = unsafe { WaitForSingleObject(*handle, 0) };
    if waited == WAIT_OBJECT_0 {
        Err(ProcError::Gone)
    } else if waited == WAIT_TIMEOUT {
        Ok(handle)
    } else {
        Err(ProcError::Unreadable)
    }
}

/// See [`crate::procinfo::start_time`].
#[allow(
    unsafe_code,
    reason = "GetProcessTimes fills four caller-owned FILETIME values"
)]
pub(super) fn start_time(pid: u32) -> Result<ProcStart, ProcError> {
    let handle = open_running(pid)?;
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: the handle is valid and was opened with the query right, and the four out
    // pointers are live for the call.
    unsafe {
        GetProcessTimes(
            *handle,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .map_err(|e| error_of(&e))?;
    Ok(ProcStart(filetime_to_u64(created)))
}

/// See [`crate::procinfo::executable`].
#[allow(
    unsafe_code,
    reason = "QueryFullProcessImageNameW fills a caller-owned UTF-16 buffer"
)]
pub(super) fn executable(pid: u32) -> Result<PathBuf, ProcError> {
    let handle = open_running(pid)?;
    let mut buf = vec![0_u16; PATH_UNITS];
    let mut len = u32::try_from(buf.len()).map_err(|_| ProcError::Unreadable)?;
    // SAFETY: the handle is valid and was opened with the query right; `buf` is writable for
    // `len` UTF-16 units, and `len` is a live in/out pointer.
    unsafe {
        QueryFullProcessImageNameW(
            *handle,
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

#[cfg(test)]
mod tests {
    use ::windows::Win32::Foundation::FILETIME;

    use super::filetime_to_u64;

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
