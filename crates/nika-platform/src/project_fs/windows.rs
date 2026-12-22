//! The Windows side of the project writes. A folder is judged on its own handle (a reparse point
//! is refused, the owner is read from it); a file takes the ACL of its folder; the rename is
//! tried again while another process holds the file.
//!
//! This module compiles on every CI run but its tests run only on Windows.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::thread;

use ::windows::Win32::Storage::FileSystem::{FILE_READ_ATTRIBUTES, READ_CONTROL};

use super::replace_with_retry;
use crate::paths::real_path;
use crate::private_fs::{self, FsError};
use crate::user::Owner;

/// Windows has no primary group in the sense of the folder rules.
pub(crate) fn primary_gid() -> Option<u32> {
    None
}

/// `path` is a folder itself (not a reparse point) and `owner`'s. Modes and groups are Unix
/// rules, so the last two arguments are not read.
pub(crate) fn check_folder(
    path: &Path,
    owner: &Owner,
    _primary_gid: Option<u32>,
    _project: bool,
) -> Result<(), FsError> {
    let dir = private_fs::open_handle(path, (FILE_READ_ATTRIBUTES | READ_CONTROL).0)?;
    let info = private_fs::handle_info(&dir)?;
    if private_fs::is_link(&info) {
        return Err(FsError::Link);
    }
    if !private_fs::is_dir(&info) {
        return Err(FsError::NotADir);
    }
    private_fs::check_file_owner(&dir, owner)
}

/// Makes the folder `path`. One that someone else made a moment ago is left for the check to
/// judge.
pub(super) fn create_folder(path: &Path) -> Result<(), FsError> {
    match fs::create_dir(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(e.into()),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// A file has no mode here.
#[allow(
    clippy::unnecessary_wraps,
    reason = "same signature as the Unix side, which reads the mode"
)]
pub(super) fn existing_mode(_path: &Path) -> Result<Option<u32>, FsError> {
    Ok(None)
}

/// A file takes the ACL of its folder.
#[allow(
    clippy::unnecessary_wraps,
    reason = "same signature as the Unix side, which sets the mode"
)]
pub(super) fn set_mode(_file: &File, _mode: u32) -> io::Result<()> {
    Ok(())
}

/// Renames `from` over `to`, again after a pause while another process holds one of them.
pub(super) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut failure = None;
    let renamed = replace_with_retry(
        &mut || {
            private_fs::replace(from, to).map_err(|e| {
                let code = e.raw_os_error().map_or(0, i32::cast_unsigned);
                failure = Some(e);
                code
            })
        },
        &mut thread::sleep,
    );
    renamed
        .map_err(|code| failure.unwrap_or_else(|| io::Error::from_raw_os_error(code.cast_signed())))
}

/// The rename is written through, and a folder cannot be flushed on Windows.
#[allow(
    clippy::unnecessary_wraps,
    reason = "same signature as the Unix side, where the folder is flushed"
)]
pub(super) fn sync_folder(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// `target` resolves below `root`, both without the verbatim prefix.
pub(super) fn is_inside(root: &Path, target: &Path) -> bool {
    real_path(target).is_ok_and(|real| real != root && real.starts_with(root))
}
