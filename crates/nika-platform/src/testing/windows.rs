//! Windows only: the prober that asks for one right on a process, as the helper process of a
//! hardening test (S3). It lives here because `unsafe` may be used in this crate only, and the
//! tests of `nika-platform` and of `nika-cli` both need it.

use std::sync::OnceLock;

use ::windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE, LUID};
use ::windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_DEBUG_NAME,
    SE_PRIVILEGE_REMOVED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use ::windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_ACCESS_RIGHTS,
    PROCESS_CREATE_PROCESS, PROCESS_CREATE_THREAD, PROCESS_DUP_HANDLE,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use ::windows::core::{Owned, PCWSTR};

/// Opens process `pid` with the right that `id` names and says what came of it, with a word and
/// never a byte of the process: `ok`, `denied` (access denied), `error0x…` (the code of another
/// error), `privilege-error0x…` (the debug privilege could not be removed, so nothing was asked)
/// or `unknown-probe`.
///
/// The ids are `vm-operation`, `vm-read`, `vm-write`, `dup-handle`, `create-thread`,
/// `create-process` and `query-limited`.
///
/// This removes the debug privilege from the token of the calling process, for good. Call it only
/// in a helper process that no other test shares.
#[must_use]
pub fn probe_process(id: &str, pid: u32) -> String {
    // Once for the process: a helper that probes two pids asks the token only the first time.
    static DROPPED: OnceLock<Result<(), i32>> = OnceLock::new();
    let Some(right) = right_of(id) else {
        return "unknown-probe".to_owned();
    };
    match DROPPED.get_or_init(|| drop_debug_privilege().map_err(|e| e.code().0)) {
        Ok(()) => open(right, pid),
        Err(code) => format!("privilege-error{code:#010x}"),
    }
}

/// The right a probe id names.
fn right_of(id: &str) -> Option<PROCESS_ACCESS_RIGHTS> {
    Some(match id {
        "vm-operation" => PROCESS_VM_OPERATION,
        "vm-read" => PROCESS_VM_READ,
        "vm-write" => PROCESS_VM_WRITE,
        "dup-handle" => PROCESS_DUP_HANDLE,
        "create-thread" => PROCESS_CREATE_THREAD,
        "create-process" => PROCESS_CREATE_PROCESS,
        "query-limited" => PROCESS_QUERY_LIMITED_INFORMATION,
        _ => return None,
    })
}

/// Takes the debug privilege out of this process's token. A token with it enabled opens any
/// process, whatever the DACL says, and the elevated shell of a CI runner may hand it down.
#[allow(
    unsafe_code,
    reason = "the privilege is removed from the process token through Win32 calls"
)]
fn drop_debug_privilege() -> ::windows::core::Result<()> {
    let mut luid = LUID::default();
    // SAFETY: a null system name, a constant privilege name and a live out pointer.
    unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_DEBUG_NAME, &raw mut luid) }?;
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle needs no closing and `token` is a live out pointer.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &raw mut token) }?;
    // SAFETY: the handle is new and owned only here; `Owned` closes it.
    let token = unsafe { Owned::new(token) };
    let removed = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_REMOVED,
        }],
    };
    // SAFETY: `token` is open for adjusting, `removed` outlives the call and no previous state is
    // asked for. The call succeeds also for a token without the privilege.
    unsafe { AdjustTokenPrivileges(*token, false, Some(&raw const removed), 0, None, None) }
}

#[allow(
    unsafe_code,
    reason = "OpenProcess takes plain values and returns a handle that is closed at once"
)]
fn open(right: PROCESS_ACCESS_RIGHTS, pid: u32) -> String {
    // SAFETY: `OpenProcess` takes plain values and returns a new handle or an error.
    match unsafe { OpenProcess(right, false, pid) } {
        Ok(handle) => {
            // SAFETY: the handle is new and owned only here; `Owned` closes it.
            drop(unsafe { Owned::new(handle) });
            "ok".to_owned()
        }
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => "denied".to_owned(),
        Err(e) => format!("error{:#010x}", e.code().0),
    }
}
