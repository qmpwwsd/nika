//! The Unix side of the safe reads: E1's no-follow, no-block open with its handle checks, and one
//! more: the file has one name.

use std::fs::{File, Metadata};
use std::path::Path;

use crate::private_fs::{self, FsError};
use crate::user::Owner;

/// Gives the open file and its size.
pub(super) fn open_regular(path: &Path, owner: &Owner) -> Result<(File, u64), FsError> {
    let (file, len) = private_fs::open_for_read(path, owner)?;
    if private_fs::link_count(&file)? != 1 {
        return Err(FsError::NotRegular);
    }
    Ok((file, len))
}

/// Unix has no reparse points; a symbolic link is not a folder to begin with.
pub(super) fn is_reparse(_meta: &Metadata) -> bool {
    false
}
