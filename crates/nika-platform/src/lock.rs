//! The host's single-instance lock: one exclusive lock on one private file.
//!
//! The lock is the standard library's own (`flock` on Unix, `LockFileEx` on Windows) and belongs
//! to the open file, so it ends with the process however the process ends.

use std::fs::{File, TryLockError};
use std::path::Path;

use crate::private_fs::{FileId, FsError, identity_of_file};
use crate::user::Owner;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix as sys;
#[cfg(windows)]
use self::windows as sys;

/// An exclusive lock on a private file, held until it is dropped.
#[derive(Debug)]
pub struct FileLock {
    file: File,
}

impl FileLock {
    /// Locks the file at `path`, creating it (private to the user) when it is not there.
    ///
    /// The file must be a regular file with one link, owned by `owner`, and is never opened
    /// through a link. Gives `None` when another holder has the lock.
    ///
    /// # Errors
    ///
    /// [`FsError::Link`], [`FsError::NotRegular`] or [`FsError::ForeignOwner`] when the path is
    /// not a file this user may lock, [`FsError::Io`] for any other failure (a missing folder is
    /// `Io(NotFound)`).
    pub fn try_acquire(path: &Path, owner: &Owner) -> Result<Option<Self>, FsError> {
        let file = sys::open_lock_file(path, owner)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }

    /// The identity of the file this lock holds open: the file it locked, wherever the path now
    /// leads. Compared with [`file_identity`](crate::private_fs::file_identity) of the path, it
    /// shows whether the path still names the locked file.
    ///
    /// # Errors
    ///
    /// [`FsError::Io`] when the OS cannot describe the handle.
    pub fn identity(&self) -> Result<FileId, FsError> {
        identity_of_file(&self.file)
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // Closing the file would release the lock too; asking first makes the release explicit
        // on every OS. A failure leaves only the close to do it.
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests;
