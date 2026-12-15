//! The Windows side of the host lock: the lock file is opened as itself (a link is not followed)
//! and checked on the open handle.
//!
//! This module compiles on every CI run but its tests run only on Windows.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use ::windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT,
};

use crate::private_fs::{FsError, check_file_owner, link_count};
use crate::user::Owner;

/// Opens `path` as the lock file: created when it is not there, never following a link. Checks
/// the handle (a regular file with one link, owned by `owner`).
pub(super) fn open_lock_file(path: &Path, owner: &Owner) -> Result<File, FsError> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)?;
    let attributes = file.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(FsError::Link);
    }
    if attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 || link_count(&file)? != 1 {
        return Err(FsError::NotRegular);
    }
    check_file_owner(&file, owner)?;
    Ok(file)
}
