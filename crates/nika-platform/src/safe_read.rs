//! Safe reads of files an agent can write (rule 9, spec 4.2): a link, a second hard link, a pipe,
//! a folder, a file of another user and, on Windows, a junction, an alternate stream or a reserved
//! name are refused before a byte is read. Only the last part of the path is checked for a link: a
//! link in a folder on the way is followed, so the caller checks the folders.
//!
//! The checks run on the open handle, and every read goes through that handle. What differs
//! between the OSes lives in `unix` and `windows`.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::private_fs::{self, FsError};
use crate::user::Owner;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix as sys;
#[cfg(windows)]
use self::windows as sys;

/// A regular single-link file of the asked owner, open for reading.
#[derive(Debug)]
pub struct SafeFile {
    file: File,
    len: u64,
}

impl SafeFile {
    /// The size the file had when it was opened.
    #[must_use]
    pub fn len(&self) -> u64 {
        self.len
    }

    /// The file was empty when it was opened.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// At most `max` bytes from `offset`; short or empty past the end.
    ///
    /// # Errors
    ///
    /// [`FsError::Io`], also for an `offset` over `i64::MAX`.
    pub fn read_at(&mut self, offset: u64, max: usize) -> Result<Vec<u8>, FsError> {
        self.file.seek(SeekFrom::Start(offset))?;
        let mut content = Vec::new();
        (&self.file)
            .take(u64::try_from(max).unwrap_or(u64::MAX))
            .read_to_end(&mut content)?;
        Ok(content)
    }

    /// The whole file, at most `max` bytes.
    ///
    /// # Errors
    ///
    /// [`FsError::TooLarge`] when the size at the open is over `max` (no byte is read then) or the
    /// file grew past `max` since; [`FsError::Io`] otherwise.
    pub fn read_all(&mut self, max: u64) -> Result<Vec<u8>, FsError> {
        self.file.seek(SeekFrom::Start(0))?;
        private_fs::read_bounded(&self.file, self.len, max)
    }
}

/// Opens the file at `path` itself: a regular file with one link, owned by `owner`. Only the last
/// part of `path` is checked: a link in a folder on the way is followed, so the caller checks the
/// folders.
///
/// # Errors
///
/// [`FsError::Link`], [`FsError::NotRegular`], [`FsError::ForeignOwner`], on Windows also
/// [`FsError::BadName`] (nothing is opened then), or [`FsError::Io`] for any other failure (a
/// missing file is `Io(NotFound)`).
pub fn open_regular(path: &Path, owner: &Owner) -> Result<SafeFile, FsError> {
    let (file, len) = sys::open_regular(path, owner)?;
    Ok(SafeFile { file, len })
}

/// Reads the file at `path`, opened as [`open_regular`] does, at most `max` bytes.
///
/// # Errors
///
/// As [`open_regular`] and [`SafeFile::read_all`].
pub fn read_bounded(path: &Path, max: u64, owner: &Owner) -> Result<Vec<u8>, FsError> {
    open_regular(path, owner)?.read_all(max)
}

/// `path` is a folder itself, not a link or, on Windows, any reparse point. A path that ends in a
/// separator is judged as the folder it leads to on Unix, and as the link itself, which is
/// refused, on Windows.
#[must_use]
pub fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !sys::is_reparse(&meta))
}

#[cfg(test)]
mod tests;
