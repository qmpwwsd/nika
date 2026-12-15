//! Test-only: reads a DACL back from the file system, so the Windows tests check what
//! `SetSecurityInfo` and the inheritance really produced and not what the code under test says it
//! did. The open and the walk are this module's own, and so are the numbers below.

use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;

use ::windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use ::windows::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT, SE_OBJECT_TYPE};
use ::windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce,
    GetSecurityDescriptorControl, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
};
use ::windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, READ_CONTROL,
};

use crate::user::win;

/// The ACE type of an access-allowed entry.
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
/// The ACE type of an access-denied entry; it has the layout of an allowed one.
const ACCESS_DENIED_ACE_TYPE: u8 = 1;

/// The access mask `FILE_ALL_ACCESS`: every right on a file or a folder.
pub(crate) const FULL_CONTROL: u32 = 0x001F_01FF;
/// The ACE flag `OBJECT_INHERIT_ACE`: files created below get the entry.
pub(crate) const OBJECT_INHERIT: u8 = 0x01;
/// The ACE flag `CONTAINER_INHERIT_ACE`: folders created below get the entry.
pub(crate) const CONTAINER_INHERIT: u8 = 0x02;
/// The ACE flag `INHERITED_ACE`: the entry came from the parent, it was not set on the object.
pub(crate) const INHERITED: u8 = 0x10;

/// One entry of a DACL.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Ace {
    /// An allow entry (a deny entry is `false`).
    pub(crate) allow: bool,
    /// Who it is for, as `S-1-…`.
    pub(crate) sid: String,
    /// The access rights.
    pub(crate) mask: u32,
    /// The ACE flags: inheritance.
    pub(crate) flags: u8,
}

/// The DACL of one object.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Dacl {
    /// The DACL does not take entries from the parent (`SE_DACL_PROTECTED`).
    pub(crate) protected: bool,
    /// The entries, in order.
    pub(crate) aces: Vec<Ace>,
}

/// The DACL of the object at `path` itself (a link is not followed).
///
/// A missing DACL, which gives everybody access, is an error, and so is an entry of a type other
/// than allow or deny: the tests would not know what to make of it.
pub(crate) fn dacl_of(path: &Path) -> io::Result<Dacl> {
    let file = OpenOptions::new()
        .access_mode((FILE_READ_ATTRIBUTES | READ_CONTROL).0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)?;
    dacl_of_handle(HANDLE(file.as_raw_handle()), SE_FILE_OBJECT)
}

/// The DACL of the object that the open `handle` names, which is of type `kind` (a file or a
/// folder, `SE_FILE_OBJECT`; a pipe, `SE_KERNEL_OBJECT`). The handle needs `READ_CONTROL` and the
/// caller keeps it open for the call. The same errors as [`dacl_of`].
#[allow(
    unsafe_code,
    reason = "the DACL is read through a Win32 call and the descriptor it allocates is freed here"
)]
pub(crate) fn dacl_of_handle(handle: HANDLE, kind: SE_OBJECT_TYPE) -> io::Result<Dacl> {
    let mut acl: *mut ACL = ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the caller keeps `handle` open for the call and it has READ_CONTROL, and both out
    // pointers are live.
    unsafe {
        GetSecurityInfo(
            handle,
            kind,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&raw mut acl),
            None,
            Some(&raw mut descriptor),
        )
    }
    .ok()?;
    let dacl = read_dacl(acl, descriptor);
    // SAFETY: the descriptor was allocated by the call above, the ACL points into it and has been
    // copied out, and the descriptor is freed only here. A failed free leaks one small block, so
    // the result is dropped.
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    dacl
}

#[allow(
    unsafe_code,
    reason = "the ACL belongs to the descriptor GetSecurityInfo allocated and is read through raw pointers"
)]
fn read_dacl(acl: *mut ACL, descriptor: PSECURITY_DESCRIPTOR) -> io::Result<Dacl> {
    if acl.is_null() {
        return Err(io::Error::other(
            "the object has no DACL, which gives everybody access",
        ));
    }
    let mut control = 0_u16;
    let mut revision = 0_u32;
    // SAFETY: `descriptor` came from GetSecurityInfo and is not freed yet, and both out pointers
    // are live.
    unsafe { GetSecurityDescriptorControl(descriptor, &raw mut control, &raw mut revision) }?;
    // SAFETY: `acl` is not null and points into `descriptor`, which is not freed yet; an ACL
    // starts with its header.
    let count = u32::from(unsafe { (*acl).AceCount });
    let mut aces = Vec::new();
    for index in 0..count {
        let mut ace: *mut c_void = ptr::null_mut();
        // SAFETY: `index` is below the entry count of this ACL, and `ace` is a live out pointer.
        unsafe { GetAce(acl, index, &raw mut ace) }?;
        aces.push(read_ace(ace.cast_const())?);
    }
    Ok(Dacl {
        protected: control & SE_DACL_PROTECTED.0 != 0,
        aces,
    })
}

#[allow(
    unsafe_code,
    reason = "an ACE is read through the pointer GetAce returned"
)]
fn read_ace(ace: *const c_void) -> io::Result<Ace> {
    // SAFETY: GetAce returned `ace`, which points at an entry inside the descriptor, and every
    // entry starts with a header.
    let header = unsafe { *ace.cast::<ACE_HEADER>() };
    let allow = match header.AceType {
        ACCESS_ALLOWED_ACE_TYPE => true,
        ACCESS_DENIED_ACE_TYPE => false,
        other => {
            return Err(io::Error::other(format!(
                "an ACE of type {other}, which the tests do not read"
            )));
        }
    };
    let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
    // SAFETY: an allowed and a denied entry share one layout, the header, the mask and then the
    // SID, which starts at `SidStart`; the entry is inside the descriptor, which is not freed yet.
    let (mask, sid) = unsafe {
        (
            (*ace).Mask,
            PSID((&raw const (*ace).SidStart).cast_mut().cast::<c_void>()),
        )
    };
    Ok(Ace {
        allow,
        sid: win::sid_to_string(sid)?,
        mask,
        flags: header.AceFlags,
    })
}
