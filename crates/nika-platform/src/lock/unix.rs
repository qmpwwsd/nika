//! The Unix side of the host lock: the lock file is opened without following a link and checked
//! on the open handle.

use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use crate::private_fs::{FsError, check_file_owner, file_open_error, link_count};
use crate::user::Owner;

/// The mode of the lock file.
const FILE_MODE: u32 = 0o600;

/// The bits of a mode that are permissions, setuid, setgid and sticky (not the file type).
const MODE_BITS: u32 = 0o7777;

/// Opens `path` as the lock file: created with mode 0600 when it is not there, never following a
/// link and never blocking. Checks the handle (a regular file with one link, owned by `owner`)
/// and tightens its mode to 0600.
pub(super) fn open_lock_file(path: &Path, owner: &Owner) -> Result<File, FsError> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(FILE_MODE)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| open_error(path, &e))?;
    let meta = file.metadata()?;
    if !meta.is_file() || link_count(&file)? != 1 {
        return Err(FsError::NotRegular);
    }
    check_file_owner(&file, owner)?;
    if meta.mode() & MODE_BITS != FILE_MODE {
        file.set_permissions(Permissions::from_mode(FILE_MODE))?;
    }
    Ok(file)
}

/// What a refused open of the lock file means: a folder cannot be opened for writing (`EISDIR`).
fn open_error(path: &Path, e: &io::Error) -> FsError {
    if e.raw_os_error() == Some(libc::EISDIR) {
        FsError::NotRegular
    } else {
        file_open_error(path, e)
    }
}
