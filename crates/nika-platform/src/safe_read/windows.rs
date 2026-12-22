//! The Windows side of the safe reads. The path and its last name are judged before anything is
//! opened; then E1's open of the file itself (never what a reparse point leads to) with its handle
//! checks, and two more: the handle is on a disk, and the file has one name.
//!
//! E1's checks come first: a pipe or a device whose facts cannot be asked answers `Io`, and a
//! file of another user with a second hard link answers `ForeignOwner`.

use std::fs::{File, Metadata};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_TYPE_DISK, GetFileType,
};

use crate::fsrules::{NameRules, check_built_path, check_data_name};
use crate::private_fs::{self, FsError};
use crate::user::Owner;

/// Gives the open file and its size.
pub(super) fn open_regular(path: &Path, owner: &Owner) -> Result<(File, u64), FsError> {
    check_path(path)?;
    let (file, len) = private_fs::open_for_read(path, owner)?;
    if !is_disk(&file) {
        return Err(FsError::NotRegular);
    }
    if private_fs::link_count(&file)? != 1 {
        return Err(FsError::NotRegular);
    }
    Ok((file, len))
}

/// The attributes name a reparse point.
pub(super) fn is_reparse(meta: &Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

/// The whole path and its last name are ones nika reads (no stream, no device name, not too long).
fn check_path(path: &Path) -> Result<(), FsError> {
    let whole = path.to_str().ok_or(FsError::BadName)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(FsError::BadName)?;
    check_built_path(whole, NameRules::Windows)?;
    check_data_name(name, NameRules::Windows)
}

/// The handle names something on a disk, not a pipe or a device.
#[allow(unsafe_code, reason = "GetFileType only reads the handle's kind")]
fn is_disk(file: &File) -> bool {
    // SAFETY: the handle is borrowed from `file`, which stays open for the call.
    unsafe { GetFileType(HANDLE(file.as_raw_handle())) == FILE_TYPE_DISK }
}
