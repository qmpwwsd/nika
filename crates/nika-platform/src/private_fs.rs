//! Private folders and files: nika's own files are agent-writable, so every read and write checks
//! what it opens (rules 9 and 11).
//!
//! The checks run on the open handle, never on the path after the fact: a link is refused by the
//! open itself, and the owner and the type are read from the handle that was opened. What differs
//! between the OSes lives in `unix` and `windows`; the order of the steps is here.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
#[cfg(any(windows, test))]
use std::time::Duration;

use crate::fsrules::{NameRules, check_built_path};
use crate::paths::Paths;
use crate::rand::random_bytes;
use crate::user::Owner;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix as sys;
#[cfg(windows)]
use self::windows as sys;

/// The ACL with one entry, full access for a user, that a user-only object gets, and the helper
/// that makes a SID from its text for the time of a call; the channel's pipe is made with both.
#[cfg(windows)]
pub(crate) use self::windows::{user_only_acl, with_sid};

/// The open of a file or folder itself and the facts of its handle, which the safe reads and the
/// project reads and writes share.
#[cfg(windows)]
pub(crate) use self::windows::{handle_info, is_dir, is_disk, is_link, open_handle};

/// How often a temp file name is drawn again when it is taken.
const TEMP_TRIES: u32 = 8;

/// The Win32 code a rename gives when the file it moves is held open with no sharing.
#[cfg(any(windows, test))]
const SHARING_VIOLATION: u32 = 32;

/// The Win32 code a rename gives when the file it would replace is held open with no sharing. A
/// permanent refusal has the same code, so it is tried just as often before it is given up.
#[cfg(any(windows, test))]
const ACCESS_DENIED: u32 = 5;

/// How often a rename is tried while a file is held.
#[cfg(any(windows, test))]
const REPLACE_ATTEMPTS: u32 = 4;

/// The pause between two tries.
#[cfg(any(windows, test))]
const RETRY_PAUSE: Duration = Duration::from_millis(50);

/// Why a private folder or file was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsError {
    /// The path is a link (a symbolic link on Unix, a reparse point on Windows).
    Link,
    /// The folder or file belongs to another user than the one asked for.
    ForeignOwner,
    /// A folder was expected and something else is there.
    NotADir,
    /// A single-link regular file was expected and something else is there (a folder, a FIFO, a
    /// file with a second hard link).
    NotRegular,
    /// The file is larger than the bound asked for.
    TooLarge,
    /// Every name tried (a temp file's or a backup folder's) is taken.
    Exists,
    /// A name or a path that came from data is not one nika writes or reads.
    BadName,
    /// A folder other users can write to.
    LooseMode,
    /// What is at a path of a project is not where or what it must be: a written file did not
    /// stay below the root or another file is found where it was written, a read's path no longer
    /// names the file it opened, or a listed folder became another one.
    Escaped,
    /// Any other error of the OS.
    Io(io::ErrorKind),
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link => f.write_str("the path is a link"),
            Self::ForeignOwner => f.write_str("the path belongs to another user"),
            Self::NotADir => f.write_str("the path is not a folder"),
            Self::NotRegular => f.write_str("the path is not a regular file with one link"),
            Self::TooLarge => f.write_str("the file is larger than allowed"),
            Self::Exists => f.write_str("every name tried is taken"),
            Self::BadName => f.write_str("bad name"),
            Self::LooseMode => f.write_str("folder open to other users"),
            Self::Escaped => f.write_str("path left the project"),
            Self::Io(kind) => write!(f, "file system error: {kind}"),
        }
    }
}

impl std::error::Error for FsError {}

impl From<io::Error> for FsError {
    fn from(e: io::Error) -> Self {
        Self::Io(e.kind())
    }
}

/// Which file a path or a handle names: device and inode on Unix, volume serial number and file
/// index on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId {
    device: u64,
    index: u64,
}

/// Makes `path` a folder only `owner` can use, creating it and any missing parent (mode 0700 on
/// Unix; on Windows a DACL with the user only).
///
/// Only the last part of `path` is checked: it must be a folder (not a link), owned by `owner`.
/// A folder that is `owner`'s but looser than that is tightened through the open handle. Parents
/// that already exist are not checked.
///
/// # Errors
///
/// [`FsError::Link`] when `path` is a link, [`FsError::ForeignOwner`] when it belongs to someone
/// else (nothing about it is changed), [`FsError::NotADir`] when it is a file, and
/// [`FsError::Io`] for any other failure.
pub fn ensure_private_dir(path: &Path, owner: &Owner) -> Result<(), FsError> {
    sys::create_dir_all_private(path)?;
    sys::open_private_dir(path, owner).map(drop)
}

/// Makes nika's two top folders, the config folder and then the state folder, private as
/// [`ensure_private_dir`] does. Both paths are judged first, before anything is made: Windows
/// would read some of them as another place (a network path, a `.` or `..` part).
///
/// # Errors
///
/// [`FsError::BadName`] (Windows only; nothing is made) and, per folder, the errors of
/// [`ensure_private_dir`]. The config folder is made and checked first: when it fails, the state
/// folder is not touched, and a refused state folder is found only after the config folder was
/// made, which stays.
pub fn ensure_top_folders(paths: &Paths, owner: &Owner) -> Result<(), FsError> {
    for path in [&paths.config_file(), &paths.state] {
        match path.to_str() {
            Some(text) => check_built_path(text, NameRules::HOST)?,
            None if cfg!(windows) => return Err(FsError::BadName),
            None => {}
        }
    }
    ensure_private_dir(&paths.config, owner)?;
    ensure_private_dir(&paths.state, owner)
}

/// Writes `bytes` to `<dir>/<name>` so that a reader sees the old content or the new, never a
/// mix: a temp file `.<name>.<16 hex>.tmp` in the same folder, written, flushed, then renamed
/// over the target. The file is private to the user (mode 0600 on Unix).
///
/// `dir` is checked like [`ensure_private_dir`] does, without creating it. An existing target
/// must be a regular file with one link, owned by `owner`. The temp file is removed on every
/// failure.
///
/// # Errors
///
/// `Io(InvalidInput)` when `name` is not one plain file name; [`FsError::Link`],
/// [`FsError::ForeignOwner`] or [`FsError::NotADir`] for `dir`; [`FsError::Link`],
/// [`FsError::NotRegular`] or [`FsError::ForeignOwner`] for an existing target;
/// [`FsError::Exists`] when no temp name was free; [`FsError::Io`] for any other failure. `Io`
/// can also come after the new content has landed, when only the flush of the folder failed.
pub fn write_private_atomic(
    dir: &Path,
    name: &str,
    bytes: &[u8],
    owner: &Owner,
) -> Result<(), FsError> {
    check_plain_name(name)?;
    let dir_handle = sys::open_private_dir(dir, owner)?;
    sys::check_target(&dir.join(name), owner)?;
    write_via_temp(dir, name, bytes, &dir_handle, random_suffix)
}

/// Writes `bytes` to a new temp file in `dir` and renames it over `<dir>/<name>`. `dir_handle` is
/// the open, checked `dir`. The temp file is removed on every failure after it was created.
fn write_via_temp(
    dir: &Path,
    name: &str,
    bytes: &[u8],
    dir_handle: &File,
    next_suffix: impl FnMut() -> io::Result<u64>,
) -> Result<(), FsError> {
    write_temp_then(
        dir,
        name,
        bytes,
        next_suffix,
        |_| Ok(()),
        |temp, _| {
            sys::replace(temp, &dir.join(name))?;
            sys::sync_dir(dir_handle)?;
            Ok(())
        },
    )
}

/// The one temp-file writer of the crate: creates the temp file of `name` in `dir`, lets
/// `prepare` set it up through its open handle, writes and flushes `bytes`, closes it and hands
/// its path and its identity (`None` when that cannot be read) to `publish`, which renames it
/// into place. A failure after the temp file was created removes it, as far as the OS allows: a
/// list that denies the delete can leave it.
pub(crate) fn write_temp_then(
    dir: &Path,
    name: &str,
    bytes: &[u8],
    next_suffix: impl FnMut() -> io::Result<u64>,
    prepare: impl FnOnce(&File) -> io::Result<()>,
    publish: impl FnOnce(&Path, Option<FileId>) -> Result<(), FsError>,
) -> Result<(), FsError> {
    let (temp, file) = create_temp_file(dir, name, next_suffix)?;
    let written = fill(file, bytes, prepare)
        .map_err(FsError::from)
        .and_then(|id| publish(&temp, id));
    if written.is_err() {
        // Best effort: the write already failed. What stays holds the new bytes, under the
        // permissions `prepare` gave it.
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// Prepares, writes and flushes `file`, reads its identity and closes it.
fn fill(
    mut file: File,
    bytes: &[u8],
    prepare: impl FnOnce(&File) -> io::Result<()>,
) -> io::Result<Option<FileId>> {
    prepare(&file)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    // Only now: on FAT and exFAT an empty file has a placeholder number that changes with the
    // first bytes.
    Ok(identity_of_file(&file).ok())
}

/// The name of the temp file of `name` that carries `suffix`.
pub(crate) fn temp_name(name: &str, suffix: u64) -> String {
    format!(".{name}.{suffix:016x}.tmp")
}

/// Reads the file at `path`, at most `max` bytes.
///
/// A link is refused by the open, a FIFO or folder is refused without blocking, the file must be
/// owned by `owner`, and one byte more than `max` is enough to refuse it, so a file that grows
/// while it is read is still caught.
///
/// # Errors
///
/// [`FsError::Link`], [`FsError::NotRegular`], [`FsError::ForeignOwner`],
/// [`FsError::TooLarge`], or [`FsError::Io`] for any other failure (a missing file is
/// `Io(NotFound)`).
pub fn read_private_bounded(path: &Path, max: u64, owner: &Owner) -> Result<Vec<u8>, FsError> {
    let (file, len) = sys::open_for_read(path, owner)?;
    read_bounded(file, len, max)
}

/// Opens the file at `path` to append to it, creating it when it is not there.
///
/// A link is refused by the open, a FIFO or folder without blocking, the file must be owned by
/// `owner` and have one name (a second hard link would let a write land in another file). The file
/// is private to the user: on Unix it is created with mode 0600 and an older, looser one of
/// `owner`'s is tightened through the open handle; on Windows it takes the DACL of its folder. The
/// folder of `path` is not checked: make it with [`ensure_private_dir`] first.
///
/// # Errors
///
/// [`FsError::Link`], [`FsError::NotRegular`], [`FsError::ForeignOwner`], or [`FsError::Io`] for
/// any other failure.
pub fn open_private_append(path: &Path, owner: &Owner) -> Result<File, FsError> {
    sys::open_for_append(path, owner)
}

/// The identity of whatever is at `path`, read without following a link.
///
/// Works for any kind of file (a folder, a socket). Two reads give the same value while the path
/// names the same file; a file replaced by another gives another value.
///
/// # Errors
///
/// [`FsError::Link`] when `path` is a link, [`FsError::Io`] otherwise (a missing path is
/// `Io(NotFound)`).
pub fn file_identity(path: &Path) -> Result<FileId, FsError> {
    identity_and_links(path).map(|(identity, _)| identity)
}

/// [`file_identity`] and how many names (hard links) that file has, both from one look.
pub(crate) fn identity_and_links(path: &Path) -> Result<(FileId, u64), FsError> {
    sys::identity_and_links(path)
}

/// The identity of the file an open handle names.
pub(crate) fn identity_of_file(file: &File) -> Result<FileId, FsError> {
    sys::identity_of_file(file)
}

/// Checks that the open `file` belongs to `owner`.
pub(crate) fn check_file_owner(file: &File, owner: &Owner) -> Result<(), FsError> {
    sys::check_file_owner(file, owner)
}

/// How many names the open `file` has (hard links).
pub(crate) fn link_count(file: &File) -> Result<u64, FsError> {
    sys::link_count(file)
}

/// An existing target of a write must be a regular file with one link, owned by `owner`; no
/// target is fine.
pub(crate) fn check_target(path: &Path, owner: &Owner) -> Result<(), FsError> {
    sys::check_target(path, owner)
}

/// Renames `from` over `to`. On Windows it is tried again while another process holds one of
/// them.
pub(crate) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    sys::replace(from, to)
}

/// Runs `attempt` until it gives anything but the code of a held file ([`SHARING_VIOLATION`] or
/// [`ACCESS_DENIED`]), at most [`REPLACE_ATTEMPTS`] times, pausing with `sleep` in between.
#[cfg(any(windows, test))]
fn replace_with_retry(
    attempt: &mut dyn FnMut() -> Result<(), u32>,
    sleep: &mut dyn FnMut(Duration),
) -> Result<(), u32> {
    for _ in 1..REPLACE_ATTEMPTS {
        match attempt() {
            Err(SHARING_VIOLATION | ACCESS_DENIED) => sleep(RETRY_PAUSE),
            other => return other,
        }
    }
    attempt()
}

/// Flushes the entries of the open folder `dir` to disk.
#[cfg(unix)]
pub(crate) fn sync_dir(dir: &File) -> io::Result<()> {
    sys::sync_dir(dir)
}

/// The file's `uid` is `owner`'s.
#[cfg(unix)]
pub(crate) fn check_uid(uid: u32, owner: &Owner) -> Result<(), FsError> {
    sys::check_owner(uid, owner)
}

/// Opens the file at `path` for reading without following a link or blocking on a FIFO: a file of
/// `owner` that is no link and no folder (on Unix a regular file), and its size. The safe reads
/// add their own checks around it.
pub(crate) fn open_for_read(path: &Path, owner: &Owner) -> Result<(File, u64), FsError> {
    sys::open_for_read(path, owner)
}

/// What a refused no-follow open of the file at `path` means: [`FsError::Link`] when the path is
/// a link, else the error as it is. Windows opens a link as itself and judges the handle, so
/// only the Unix side needs this.
#[cfg(unix)]
pub(crate) fn file_open_error(path: &Path, e: &io::Error) -> FsError {
    sys::file_open_error(path, e)
}

/// `name` is one plain file name: no separator, not empty, not `.` or `..`, and nothing that
/// names a stream or a drive.
fn check_plain_name(name: &str) -> Result<(), FsError> {
    let mut parts = Path::new(name).components();
    let one = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(only)), None) if only == name
    );
    let odd = name.contains('\0') || (cfg!(windows) && name.contains([':', '\\']));
    if one && !odd {
        Ok(())
    } else {
        Err(FsError::Io(io::ErrorKind::InvalidInput))
    }
}

/// 8 random bytes from the OS as the number a temp name carries.
pub(crate) fn random_suffix() -> io::Result<u64> {
    random_bytes::<8>().map(u64::from_be_bytes)
}

/// Creates the temp file `<dir>/.<name>.<16 hex>.tmp`, a new file that was never there. A taken
/// name is not reused or followed: another suffix is drawn, up to [`TEMP_TRIES`] times.
fn create_temp_file(
    dir: &Path,
    name: &str,
    mut next_suffix: impl FnMut() -> io::Result<u64>,
) -> Result<(PathBuf, File), FsError> {
    for _ in 0..TEMP_TRIES {
        let path = dir.join(temp_name(name, next_suffix()?));
        match sys::create_temp(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(FsError::Exists)
}

/// Reads `reader` whole, refusing more than `max` bytes. `len_hint` is the size the file had when
/// it was opened.
pub(crate) fn read_bounded(reader: impl Read, len_hint: u64, max: u64) -> Result<Vec<u8>, FsError> {
    if len_hint > max {
        return Err(FsError::TooLarge);
    }
    let mut content = Vec::new();
    // Room for the file as it was: the hint is at most `max`, and an allocation that fails is an
    // error, not an abort.
    content
        .try_reserve_exact(usize::try_from(len_hint).unwrap_or(0))
        .map_err(|_| FsError::Io(io::ErrorKind::OutOfMemory))?;
    reader
        .take(max.saturating_add(1))
        .read_to_end(&mut content)?;
    if !u64::try_from(content.len()).is_ok_and(|len| len <= max) {
        return Err(FsError::TooLarge);
    }
    Ok(content)
}

#[cfg(test)]
pub(crate) mod tests;
