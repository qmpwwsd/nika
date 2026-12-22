//! The Windows side of the project writes. A folder is judged on its own handle (a reparse point
//! is refused, the owner is read from it); a file takes the ACL of its folder; the rename is
//! tried again while another process holds a file; what was written is judged by the path of its
//! handle.
//!
//! This module compiles on every CI run but its tests run only on Windows.

use std::fs::{self, File};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::thread;

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FileDispositionInfo,
    GetFinalPathNameByHandleW, READ_CONTROL, SetFileInformationByHandle,
};

use super::{is_below, replace_with_retry};
use crate::private_fs::{self, FsError};
use crate::user::Owner;

/// How often the final path is asked for while its length grows.
const FINAL_PATH_TRIES: u32 = 4;

/// The most UTF-16 units a Windows path can have.
const MAX_FINAL_PATH_UNITS: usize = 32_768;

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

/// Renames `from` over `to`, again after a pause while another process holds one of them (a
/// held `from` gives a sharing violation, a held `to` an access denied).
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

/// `Ok` when the file at `target` is below `root`: it is no link, the path Windows gives for
/// its handle is below the root's, and every folder from the root down passes [`check_folder`]
/// again. Else it is deleted, through a handle of its own, and the answer is
/// [`FsError::Escaped`].
///
/// The first handle asks for the attributes only, so that a scanner that holds a new file for a
/// moment does not fail a good write; `DELETE` is asked for only once the file is judged
/// outside.
pub(super) fn remove_unless_inside(
    root: &Path,
    target: &Path,
    owner: &Owner,
) -> Result<(), FsError> {
    // A target that cannot be opened is outside, and there is no handle to delete it by.
    let Ok(seen) = private_fs::open_handle(target, FILE_READ_ATTRIBUTES.0) else {
        return Err(FsError::Escaped);
    };
    if is_inside(&seen, root, target, owner) {
        return Ok(());
    }
    // Best effort: the refusal is what the caller must see.
    let _ = delete_same_file(target, &seen);
    Err(FsError::Escaped)
}

/// Judges the open file `seen`, which was opened at `target`. Whatever cannot be read counts as
/// outside.
fn is_inside(seen: &File, root: &Path, target: &Path, owner: &Owner) -> bool {
    // A handle on a link gives the link's own path, which says nothing of where it leads.
    if private_fs::handle_info(seen).map_or(true, |info| private_fs::is_link(&info)) {
        return false;
    }
    let (Some(real), Some(root_text)) = (final_path(seen), root.to_str()) else {
        return false;
    };
    let Some(below) = target.strip_prefix(root).ok().and_then(Path::parent) else {
        return false;
    };
    let is_folder = |dir: &Path| check_folder(dir, owner, None, true).is_ok();
    let mut dir = root.to_path_buf();
    is_below(&real, root_text)
        && is_folder(&dir)
        && below.components().all(|part| {
            dir.push(part);
            is_folder(&dir)
        })
}

/// The path of the open `file` with its links resolved, `\\?\` prefix included. `None` when
/// Windows gives none or it is not Unicode.
#[allow(
    unsafe_code,
    reason = "GetFinalPathNameByHandleW fills a buffer the caller owns"
)]
fn final_path(file: &File) -> Option<String> {
    let mut buffer = vec![0_u16; 260];
    // A buffer that is too small is answered with the size needed. The path can be renamed to a
    // longer one before the next call, so the loop is bounded.
    for _ in 0..FINAL_PATH_TRIES {
        // SAFETY: the handle is borrowed from `file`, which stays open for the call, and the
        // binding passes `buffer`'s pointer with its own length.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                HANDLE(file.as_raw_handle()),
                &mut buffer,
                FILE_NAME_NORMALIZED,
            )
        };
        let length = usize::try_from(length).ok()?;
        if length == 0 {
            return None;
        }
        if length < buffer.len() {
            return String::from_utf16(buffer.get(..length)?).ok();
        }
        if length > MAX_FINAL_PATH_UNITS {
            return None;
        }
        buffer.resize(length, 0);
    }
    None
}

/// Deletes the file at `target` through a handle with `DELETE` access, only when that handle
/// names the same file as `seen` and is not a folder (a junction, which is a link, is removed
/// itself).
#[allow(
    unsafe_code,
    reason = "SetFileInformationByHandle reads a struct the caller owns"
)]
fn delete_same_file(target: &Path, seen: &File) -> Result<(), FsError> {
    let file = private_fs::open_handle(target, (DELETE | FILE_READ_ATTRIBUTES).0)?;
    let info = private_fs::handle_info(&file)?;
    let folder = private_fs::is_dir(&info) && !private_fs::is_link(&info);
    if folder || private_fs::identity_of_file(&file)? != private_fs::identity_of_file(seen)? {
        return Err(FsError::Escaped);
    }
    let disposition = FILE_DISPOSITION_INFO {
        DeleteFile: true.into(),
    };
    let size = u32::try_from(size_of::<FILE_DISPOSITION_INFO>())
        .map_err(|_| FsError::Io(io::ErrorKind::InvalidInput))?;
    // SAFETY: the handle is borrowed from `file`, which stays open for the call and was opened
    // with DELETE; `disposition` is a live struct of the class named and `size` is its size.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            (&raw const disposition).cast(),
            size,
        )
    }
    .map_err(io::Error::from)?;
    Ok(())
}
