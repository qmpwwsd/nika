//! Windows: a DACL on the host's own process, so that another program of the same user cannot open
//! it to operate on, read or write its memory, copy its handles, start a thread in it or create a
//! process from it (`PROCESS_VM_OPERATION`, `PROCESS_VM_READ`, `PROCESS_VM_WRITE`,
//! `PROCESS_DUP_HANDLE`, `PROCESS_CREATE_THREAD` and `PROCESS_CREATE_PROCESS`).
//!
//! This is a speed bump, not a boundary: the user owns the process, and the owner of an object
//! keeps an implicit `WRITE_DAC` while no OWNER RIGHTS entry is in its DACL, so a program of the
//! user can take the entry out again and then open the process. It stops the plain `OpenProcess`
//! that asks for those rights. The other ways round the DACL are listed for ADR 0023.
//!
//! This module compiles on every CI run but its tests run only on Windows.

use std::io;
use std::ptr;

use ::windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, WIN32_ERROR};
use ::windows::Win32::Security::Authorization::{
    DENY_ACCESS, EXPLICIT_ACCESS_W, GetSecurityInfo, NO_MULTIPLE_TRUSTEE, SE_KERNEL_OBJECT,
    SetEntriesInAclW, SetSecurityInfo, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
};
use ::windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID,
};
use ::windows::Win32::System::Threading::{
    GetCurrentProcess, PROCESS_CREATE_PROCESS, PROCESS_CREATE_THREAD, PROCESS_DUP_HANDLE,
    PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use ::windows::core::{Owned, PWSTR};

use crate::private_fs::with_sid;
use crate::user::win;

/// The rights on this process that the user is denied. Everything else the DACL grants stays, the
/// query right among it, which a client needs to check the host (S10).
const DENIED: u32 = PROCESS_VM_OPERATION.0
    | PROCESS_VM_READ.0
    | PROCESS_VM_WRITE.0
    | PROCESS_DUP_HANDLE.0
    | PROCESS_CREATE_THREAD.0
    | PROCESS_CREATE_PROCESS.0;

/// Denies the user of this process [`DENIED`] on this process.
pub(super) fn deny_user() -> io::Result<()> {
    let user = win::token_user_sid()?;
    with_sid(&user, add_deny_entry)
}

/// Reads the DACL of this process, puts an entry that denies `user` in front of it and sets the
/// result. The descriptor that holds the old DACL and the merged ACL are each freed once, by
/// their [`Owned`] wrappers, whichever way the function returns.
#[allow(
    unsafe_code,
    reason = "the DACL of the process is read, merged and set through Win32 calls"
)]
fn add_deny_entry(user: PSID) -> io::Result<()> {
    let mut old: *mut ACL = ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `GetCurrentProcess` is a pseudo handle with full access that needs no closing, and
    // both out pointers are live. On success `old` points into `descriptor`.
    let status = unsafe {
        GetSecurityInfo(
            GetCurrentProcess(),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&raw mut old),
            None,
            Some(&raw mut descriptor),
        )
    };
    check(status)?;
    // SAFETY: the call above allocated the descriptor with `LocalAlloc` and only this owns it.
    // `old` is used only while it lives.
    let _descriptor = unsafe { Owned::new(HLOCAL(descriptor.0)) };
    // A missing DACL lets everyone do everything, so an ACL made from nothing but the denying
    // entry would also take away the query right.
    if old.is_null() {
        return Err(io::Error::other("the process has no DACL"));
    }
    let deny = EXPLICIT_ACCESS_W {
        grfAccessPermissions: DENIED,
        grfAccessMode: DENY_ACCESS,
        grfInheritance: NO_INHERITANCE,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: ptr::null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_USER,
            // With `TRUSTEE_IS_SID` the field holds the SID itself, not a name.
            ptstrName: PWSTR(user.0.cast()),
        },
    };
    let mut merged: *mut ACL = ptr::null_mut();
    // SAFETY: `deny`, the SID it names and the old ACL (inside `descriptor`) outlive the call, and
    // `merged` is a live out pointer.
    let status =
        unsafe { SetEntriesInAclW(Some(&[deny]), Some(old.cast_const()), &raw mut merged) };
    check(status)?;
    // Nothing may be set from a null ACL: `SetSecurityInfo` would take it as a DACL that grants
    // everyone everything. No unit test reaches this: a deny entry put in front of an ACL that is
    // not null (checked above) always gives an ACL, so only a broken `SetEntriesInAclW` that
    // reports success with no result gets here.
    if merged.is_null() {
        return Err(io::Error::other("no ACL was made"));
    }
    // SAFETY: on success `merged` is an ACL allocated with `LocalAlloc` that only this owns.
    let _merged = unsafe { Owned::new(HLOCAL(merged.cast())) };
    // SAFETY: the pseudo handle has `WRITE_DAC`, and `merged` is a valid ACL that outlives the
    // call.
    let status = unsafe {
        SetSecurityInfo(
            GetCurrentProcess(),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(merged.cast_const()),
            None,
        )
    };
    check(status)
}

/// The error of a call that answers with a Win32 error code.
fn check(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status.0.cast_signed()))
    }
}
