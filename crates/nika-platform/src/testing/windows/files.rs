//! File-system objects the Windows tests need and std cannot make.

use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io;
use std::iter;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;

use ::windows::Win32::Foundation::{GENERIC_WRITE, HANDLE, HLOCAL, LocalFree};
use ::windows::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetSecurityInfo, SE_FILE_OBJECT, SetEntriesInAclW,
    SetSecurityInfo, TRUSTEE_IS_SID, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
};
use ::windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE, PSECURITY_DESCRIPTOR,
};
use ::windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, READ_CONTROL, WRITE_DAC,
};
use ::windows::Win32::System::IO::DeviceIoControl;
use ::windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
use ::windows::Win32::System::SystemServices::IO_REPARSE_TAG_MOUNT_POINT;
use ::windows::core::PWSTR;

use crate::private_fs;

/// Makes `link` a junction (a mount point) to the folder `target`, a plain `X:\…` path, without
/// `\\?\`. Unlike a symbolic link it needs no right beyond writing the folder.
///
/// # Errors
///
/// The error of making or opening `link` or of the reparse call.
#[allow(
    unsafe_code,
    reason = "DeviceIoControl sets the reparse point from a buffer the caller owns"
)]
pub fn make_junction(link: &Path, target: &Path) -> io::Result<()> {
    let buffer = mount_point_buffer(target)?;
    let size = u32::try_from(buffer.len()).map_err(|_| too_long())?;
    fs::create_dir(link)?;
    let folder = OpenOptions::new()
        .access_mode(GENERIC_WRITE.0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(link)?;
    let mut returned = 0_u32;
    // SAFETY: the handle is borrowed from `folder`, which stays open for the call; `buffer` holds
    // `size` readable bytes and `returned` is a live out pointer; no output buffer and no
    // overlapped structure are given.
    unsafe {
        DeviceIoControl(
            HANDLE(folder.as_raw_handle()),
            FSCTL_SET_REPARSE_POINT,
            Some(buffer.as_ptr().cast::<c_void>()),
            size,
            None,
            0,
            Some(&raw mut returned),
            None,
        )
    }?;
    Ok(())
}

/// Adds to the DACL of `path` an entry that gives Everyone the rights of `mask`, on that object
/// only: nothing created below it inherits the entry.
///
/// # Errors
///
/// The error of opening `path` or of reading, building or setting the DACL.
#[allow(
    unsafe_code,
    reason = "the DACL is read, merged with one entry and set through the object's handle"
)]
pub fn grant_to_everyone(path: &Path, mask: u32) -> io::Result<()> {
    let object = private_fs::open_handle(path, (READ_CONTROL | WRITE_DAC).0)?;
    let handle = HANDLE(object.as_raw_handle());
    let mut old: *mut ACL = ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the handle is borrowed from `object`, which stays open for the call and was opened
    // with READ_CONTROL, and both out pointers are live.
    unsafe {
        GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&raw mut old),
            None,
            Some(&raw mut descriptor),
        )
    }
    .ok()?;
    let granted = private_fs::with_sid("S-1-1-0", |everyone| {
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: mask,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
                // A trustee given as a SID holds the SID where a name would be.
                ptstrName: PWSTR(everyone.0.cast()),
                ..TRUSTEE_W::default()
            },
        };
        let mut new: *mut ACL = ptr::null_mut();
        // SAFETY: the one entry and the SID it names are live, `old` points into `descriptor`,
        // which is not yet freed, and `new` is a live out pointer.
        unsafe { SetEntriesInAclW(Some(&[entry]), Some(old), &raw mut new) }.ok()?;
        // SAFETY: the handle is borrowed from `object` and was opened with WRITE_DAC; `new` is
        // the ACL the call above made.
        let set = unsafe {
            SetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(new),
                None,
            )
        }
        .ok();
        // SAFETY: `new` was allocated by `SetEntriesInAclW` and is freed only here. A failed
        // free leaks one small block, so the result is dropped.
        let _ = unsafe { LocalFree(Some(HLOCAL(new.cast()))) };
        Ok(set?)
    });
    // SAFETY: the descriptor was allocated by `GetSecurityInfo`, nothing reads `old` after this
    // point and the descriptor is freed only here. A failed free leaks one small block.
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    granted
}

/// The `REPARSE_DATA_BUFFER` of a mount point: the tag, the data length, a reserved word, the
/// offset and length in bytes of the substitute name `\??\<target>` and of the print name
/// `<target>` (neither length counts its NUL), then both names, each NUL-terminated.
fn mount_point_buffer(target: &Path) -> io::Result<Vec<u8>> {
    let print: Vec<u16> = target.as_os_str().encode_wide().collect();
    let substitute: Vec<u16> = r"\??\"
        .encode_utf16()
        .chain(print.iter().copied())
        .collect();
    let bytes = |units: usize| u16::try_from(units * 2).map_err(|_| too_long());
    let (substitute_len, print_len) = (bytes(substitute.len())?, bytes(print.len())?);
    let names: Vec<u8> = substitute
        .into_iter()
        .chain(iter::once(0))
        .chain(print)
        .chain(iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    let data_len = u16::try_from(8 + names.len()).map_err(|_| too_long())?;

    let mut buffer = IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes().to_vec();
    for word in [
        data_len,
        0,
        0,
        substitute_len,
        substitute_len + 2,
        print_len,
    ] {
        buffer.extend(word.to_le_bytes());
    }
    buffer.extend(names);
    Ok(buffer)
}

fn too_long() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "junction target too long")
}
