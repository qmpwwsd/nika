//! The Unix side of the private file operations. No link is followed (`O_NOFOLLOW`) and every
//! check reads the open handle (`fstat`); the folder's mode is tightened through that handle
//! (`fchmod`), never by path.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use super::{FileId, FsError};
use crate::user::Owner;

/// The mode of a private folder.
const DIR_MODE: u32 = 0o700;

/// The mode of a private file.
const FILE_MODE: u32 = 0o600;

/// The bits of a mode that are permissions, setuid, setgid and sticky (not the file type).
const MODE_BITS: u32 = 0o7777;

/// Creates `path` and every missing parent with mode 0700.
///
/// A path that is already there, as a folder or not, is left for [`open_private_dir`] to judge.
pub(super) fn create_dir_all_private(path: &Path) -> Result<(), FsError> {
    match DirBuilder::new()
        .recursive(true)
        .mode(DIR_MODE)
        .create(path)
    {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(e.into()),
        // Created, or there already: a file, a link that leads nowhere, or a folder made by
        // someone else a moment ago. The open that follows says which.
        Ok(()) | Err(_) => Ok(()),
    }
}

/// Opens the folder at `path` without following a link, checks the handle (a folder, owned by
/// `owner`) and sets its mode to 0700 through it.
pub(super) fn open_private_dir(path: &Path, owner: &Owner) -> Result<File, FsError> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| dir_open_error(path, &e))?;
    let meta = dir.metadata()?;
    if !meta.is_dir() {
        return Err(FsError::NotADir);
    }
    check_owner(meta.uid(), owner)?;
    if meta.mode() & MODE_BITS != DIR_MODE {
        dir.set_permissions(Permissions::from_mode(DIR_MODE))?;
    }
    Ok(dir)
}

/// What a refused open of a folder means. Linux answers `ENOTDIR` and macOS `ELOOP` for a link
/// opened with `O_DIRECTORY | O_NOFOLLOW`, so the path is looked at to tell a link from a file:
/// this only picks which refusal is reported.
fn dir_open_error(path: &Path, e: &io::Error) -> FsError {
    let raw = e.raw_os_error();
    if matches!(raw, Some(libc::ELOOP | libc::ENOTDIR)) && is_link(path) {
        FsError::Link
    } else if raw == Some(libc::ENOTDIR) && fs::symlink_metadata(path).is_ok() {
        FsError::NotADir
    } else {
        FsError::Io(e.kind())
    }
}

/// What a refused open of a file means: a link, or the error as it is.
pub(super) fn file_open_error(path: &Path, e: &io::Error) -> FsError {
    if matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) && is_link(path) {
        FsError::Link
    } else {
        FsError::Io(e.kind())
    }
}

/// `path` is a symbolic link (not followed).
fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// The file's `uid` is `owner`'s.
pub(super) fn check_owner(uid: u32, owner: &Owner) -> Result<(), FsError> {
    match owner {
        Owner::Uid(want) if *want == uid => Ok(()),
        _ => Err(FsError::ForeignOwner),
    }
}

/// Checks that the open `file` belongs to `owner`.
pub(super) fn check_file_owner(file: &File, owner: &Owner) -> Result<(), FsError> {
    check_owner(file.metadata()?.uid(), owner)
}

/// How many names the open `file` has (hard links).
pub(super) fn link_count(file: &File) -> Result<u64, FsError> {
    Ok(file.metadata()?.nlink())
}

/// An existing target of a write must be a regular file with one link, owned by `owner`; no
/// target is fine.
pub(super) fn check_target(path: &Path, owner: &Owner) -> Result<(), FsError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let kind = meta.file_type();
    if kind.is_symlink() {
        Err(FsError::Link)
    } else if !kind.is_file() || meta.nlink() != 1 {
        Err(FsError::NotRegular)
    } else {
        check_owner(meta.uid(), owner)
    }
}

/// Creates the new file `path` with mode 0600, never following a link and never reusing a name.
pub(super) fn create_temp(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    // The umask can only remove bits from the mode above; this makes it exact.
    if let Err(e) = file.set_permissions(Permissions::from_mode(FILE_MODE)) {
        // Best effort: the error being returned is the one that matters.
        let _ = fs::remove_file(path);
        return Err(e);
    }
    Ok(file)
}

/// Renames `from` over `to`.
pub(super) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

/// Flushes the folder's entries (the rename) to disk.
pub(super) fn sync_dir(dir: &File) -> io::Result<()> {
    dir.sync_all()
}

/// Opens the file at `path` for reading without following a link and without blocking on a FIFO,
/// and checks the handle: a regular file owned by `owner`. Gives the file and its size.
pub(super) fn open_for_read(path: &Path, owner: &Owner) -> Result<(File, u64), FsError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| file_open_error(path, &e))?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(FsError::NotRegular);
    }
    check_owner(meta.uid(), owner)?;
    Ok((file, meta.len()))
}

/// Opens the file at `path` to append to it (creating it with mode 0600) without following a link
/// and without blocking on a FIFO, checks the handle (a regular file with one link, owned by
/// `owner`) and makes its mode 0600 through it.
pub(super) fn open_for_append(path: &Path, owner: &Owner) -> Result<File, FsError> {
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(FILE_MODE)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| append_open_error(path, &e))?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(FsError::NotRegular);
    }
    check_owner(meta.uid(), owner)?;
    // The umask can only remove bits from the mode above, and an older file may be looser.
    if meta.mode() & MODE_BITS != FILE_MODE {
        file.set_permissions(Permissions::from_mode(FILE_MODE))?;
    }
    Ok(file)
}

/// What a refused open to append means: a folder, a FIFO or a socket at `path` is not a regular
/// file (the open for writing fails on them with its own error), anything else is read as for any
/// file. This only picks which refusal is reported.
fn append_open_error(path: &Path, e: &io::Error) -> FsError {
    let special = fs::symlink_metadata(path).is_ok_and(|m| !m.is_file() && !m.is_symlink());
    if special {
        FsError::NotRegular
    } else {
        file_open_error(path, e)
    }
}

/// The identity and the link count of whatever is at `path`, from one `lstat`: refused when it
/// is a link, which is not followed.
pub(super) fn identity_and_links(path: &Path) -> Result<(FileId, u64), FsError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(FsError::Link);
    }
    Ok((id_of(&meta), meta.nlink()))
}

/// The identity of the file an open handle names.
pub(super) fn identity_of_file(file: &File) -> Result<FileId, FsError> {
    Ok(id_of(&file.metadata()?))
}

fn id_of(meta: &fs::Metadata) -> FileId {
    FileId {
        device: meta.dev(),
        index: meta.ino(),
    }
}
