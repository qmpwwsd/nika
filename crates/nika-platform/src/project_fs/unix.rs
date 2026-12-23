//! The Unix side of the project reads, listings and writes: modes and owners from `lstat`, the
//! open and the kind of an entry, new folders and the temp file's mode set through open handles,
//! and the rename flushed through the folder.

use std::convert::Infallible;
use std::fs::{self, DirBuilder, DirEntry, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use super::NodeKind;
use crate::fsrules::folder_mode_verdict;
use crate::private_fs::{self, FileId, FsError};
use crate::user::Owner;

/// The mode of a folder made inside a project.
const FOLDER_MODE: u32 = 0o755;

/// The setgid bit, which a new folder takes from its parent and keeps.
const SETGID: u32 = 0o2000;

/// The user's primary group.
#[allow(
    unsafe_code,
    clippy::unnecessary_wraps,
    reason = "std has no call for the group id; Windows has none"
)]
pub(crate) fn primary_gid() -> Option<u32> {
    // SAFETY: `getgid` takes no arguments, touches no memory of ours and cannot fail.
    Some(unsafe { libc::getgid() })
}

/// `path` is a folder itself (not a link), `owner`'s, with a mode nika writes below: for a
/// `project` folder see [`folder_mode_verdict`].
pub(crate) fn check_folder(
    path: &Path,
    owner: &Owner,
    primary_gid: Option<u32>,
    project: bool,
) -> Result<(), FsError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(FsError::Link);
    }
    if !meta.is_dir() {
        return Err(FsError::NotADir);
    }
    private_fs::check_uid(meta.uid(), owner)?;
    folder_mode_verdict(
        meta.mode(),
        meta.gid(),
        primary_gid,
        cfg!(target_os = "linux"),
        project,
    )
}

/// Makes the folder `path` with mode 0755 whatever the umask is. One that someone else made a
/// moment ago is left for the check to judge.
pub(super) fn create_folder(path: &Path) -> Result<(), FsError> {
    match DirBuilder::new().mode(FOLDER_MODE).create(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        created => created?,
    }
    let dir = open_folder(path)?;
    let mode = dir.metadata()?.mode();
    dir.set_permissions(Permissions::from_mode(mode & SETGID | FOLDER_MODE))?;
    Ok(())
}

/// Opens the file at `path` to read it, as [`private_fs::open_for_read`] does.
pub(super) fn open_file(path: &Path, owner: &Owner) -> Result<(File, u64), FsError> {
    private_fs::open_for_read(path, owner)
}

/// std gives no path of an open file, so the identity of the path is the whole check here.
pub(super) fn is_at(_file: &File, _path: &Path) -> bool {
    true
}

/// What the entry itself is; a link is not followed.
pub(super) fn node_kind(entry: &DirEntry) -> io::Result<NodeKind> {
    let kind = entry.file_type()?;
    Ok(if kind.is_file() {
        NodeKind::File
    } else if kind.is_dir() {
        NodeKind::Folder
    } else {
        NodeKind::Other
    })
}

/// The mode of the file at `path`, `None` when there is none.
pub(super) fn existing_mode(path: &Path) -> Result<Option<u32>, FsError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta.mode())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// What a replaced file keeps besides its mode: nothing on Unix, so none is ever made.
pub(crate) struct Access(Infallible);

/// The mode is all of a file's permissions here.
#[allow(
    clippy::unnecessary_wraps,
    reason = "same signature as the Windows side, which reads the DACL"
)]
pub(super) fn existing_access(_target: &Path) -> Result<Option<Access>, FsError> {
    Ok(None)
}

/// Gives the open `file` the mode `mode`.
pub(super) fn set_access(file: &File, _access: Option<&Access>, mode: u32) -> io::Result<()> {
    file.set_permissions(Permissions::from_mode(mode))
}

/// Flushes the entries of the folder `dir` (the rename) to disk.
pub(super) fn sync_folder(dir: &Path) -> io::Result<()> {
    private_fs::sync_dir(&open_folder(dir)?)
}

/// Opens the folder at `path`: a link or anything else that is not a folder is an error.
fn open_folder(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

/// `Ok` when `target` is below `root` (see `is_inside`); else the answer is
/// [`FsError::Escaped`], and what is at `target` is unlinked only when it is the file nika wrote
/// (`written`). A link, a folder, another file or an identity that cannot be read stays. The
/// owners of the folders are not read again here.
pub(super) fn remove_unless_inside(
    root: &Path,
    target: &Path,
    _owner: &Owner,
    written: Option<FileId>,
) -> Result<(), FsError> {
    if is_inside(root, target) {
        return Ok(());
    }
    // Reading the identity follows no link and refuses one.
    if written.is_some_and(|w| private_fs::file_identity(target) == Ok(w)) {
        // Best effort: the refusal is what the caller must see.
        let _ = fs::remove_file(target);
    }
    Err(FsError::Escaped)
}

/// `target` is below `root`: every folder from the root down is a folder itself, and the target
/// resolves inside.
fn is_inside(root: &Path, target: &Path) -> bool {
    let Some(below) = target.strip_prefix(root).ok().and_then(Path::parent) else {
        return false;
    };
    let mut dir = root.to_path_buf();
    let is_folder = |dir: &Path| fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir());
    if !is_folder(&dir) {
        return false;
    }
    for part in below.components() {
        dir.push(part);
        if !is_folder(&dir) {
            return false;
        }
    }
    fs::canonicalize(target).is_ok_and(|real| real != root && real.starts_with(root))
}
