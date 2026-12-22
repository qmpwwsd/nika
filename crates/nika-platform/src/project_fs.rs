//! Writes into a user's project (rule 11). An agent can write in the project at the same time, so
//! every folder from the root down is checked before a byte is written, the file goes in through a
//! temp file and a rename, and after the rename the target must still resolve below the root, else
//! it is removed and the write is refused. The file then found there must be the one written.
//!
//! What differs between the OSes lives in `unix` and `windows`; the order of the steps is here.

use std::io;
use std::path::{Path, PathBuf};
#[cfg(any(windows, test))]
use std::time::Duration;

#[cfg(any(windows, test))]
use crate::fsrules::key_text;
use crate::fsrules::{NameRules, check_built_path, check_rel_path, new_file_mode};
use crate::paths::real_path;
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

/// The one check of an existing folder, which the backups make too.
pub(crate) use self::sys::check_folder;
/// The user's primary group on Unix, `None` on Windows.
pub(crate) use self::sys::primary_gid;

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

/// What a file that is not there yet is made with. An existing one keeps its permissions minus
/// group and other write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFile {
    /// Mode 0600 on Unix, the folder's ACL on Windows.
    Private,
    /// Mode 0644 on Unix, the folder's ACL on Windows.
    Shared,
}

/// The root folder of a project, checked and resolved, that writes go below.
#[derive(Debug, Clone)]
pub struct ProjectRoot {
    root: PathBuf,
    owner: Owner,
    primary_gid: Option<u32>,
}

impl ProjectRoot {
    /// Takes `root` as the folder writes go below: a folder itself (not a link), `owner`'s, that
    /// other users cannot write to. What is kept is its real path.
    ///
    /// # Errors
    ///
    /// [`FsError::Link`], [`FsError::NotADir`], [`FsError::ForeignOwner`],
    /// [`FsError::LooseMode`], [`FsError::BadName`] (Windows: a path that would be read as
    /// another, or that is not Unicode), or [`FsError::Io`] (a missing folder is `Io(NotFound)`).
    pub fn open(root: &Path, owner: &Owner) -> Result<Self, FsError> {
        // Before the path is touched: Windows contacts the host of a network path and offers
        // it the user's login. Windows reads only Unicode paths; Unix refuses nothing here.
        match root.to_str() {
            Some(given) => check_built_path(given, NameRules::HOST)?,
            None if cfg!(windows) => return Err(FsError::BadName),
            None => {}
        }
        let primary_gid = primary_gid();
        // The path as given, before `real_path` would follow a link at its end.
        check_folder(root, owner, primary_gid, true)?;
        let root = real_path(root)?;
        check_built_path(&root.to_string_lossy(), NameRules::HOST)?;
        Ok(Self {
            root,
            owner: owner.clone(),
            primary_gid,
        })
    }

    /// Writes `bytes` to `rel` (parts joined with `/`) below the root, so that a reader sees the
    /// old content or the new, never a mix, and gives back the file's path below the real root.
    /// Missing folders are made with mode 0755.
    ///
    /// No backup is taken: the caller does that first with
    /// `backup::backup_file` and writes nothing when it fails.
    ///
    /// # Errors
    ///
    /// [`FsError::BadName`] for `rel`; [`FsError::Link`], [`FsError::NotADir`],
    /// [`FsError::ForeignOwner`] or [`FsError::LooseMode`] for a folder; [`FsError::Link`],
    /// [`FsError::NotRegular`] or [`FsError::ForeignOwner`] for an existing target;
    /// [`FsError::Escaped`] when the written file did not stay below the root (what is at the
    /// target then is removed), or when the file at the target is not the one written or cannot
    /// be told apart (nothing is removed, and the written file may be outside the root);
    /// [`FsError::Exists`] or [`FsError::Io`] otherwise.
    pub fn write(&self, rel: &str, bytes: &[u8], new: NewFile) -> Result<PathBuf, FsError> {
        self.write_inner(rel, bytes, new, &|| {}, &|| {})
    }

    /// [`Self::write`] with two hooks where a test swaps a folder: `before_temp` runs after the
    /// checks and before the temp file, `before_check` after the rename and before the checks of
    /// what was written.
    pub(crate) fn write_inner(
        &self,
        rel: &str,
        bytes: &[u8],
        new: NewFile,
        before_temp: &dyn Fn(),
        before_check: &dyn Fn(),
    ) -> Result<PathBuf, FsError> {
        let parts = check_rel_path(rel, NameRules::HOST)?;
        // `split` always gives one part, and the check refuses an empty one.
        let Some((name, folders)) = parts.split_last() else {
            return Err(FsError::BadName);
        };
        let mut dir = self.root.clone();
        dir.extend(folders);
        let target = dir.join(name);
        // The temp file's path is the longest of the write: refuse it before anything is made.
        for path in [&target, &dir.join(private_fs::temp_name(name, 0))] {
            check_built_path(&path.to_string_lossy(), NameRules::HOST)?;
        }
        self.ensure_folders(folders)?;
        private_fs::check_target(&target, &self.owner)?;
        let mode = new_file_mode(sys::existing_mode(&target)?, new == NewFile::Private);
        before_temp();
        let mut flushed = Ok(());
        // Which file nika wrote, read from the temp file's handle.
        let mut written = None;
        private_fs::write_temp_then(
            &dir,
            name,
            bytes,
            private_fs::random_suffix,
            |file| sys::set_mode(file, mode),
            |temp, identity| {
                written = identity;
                sys::rename(temp, &target)?;
                // Kept for later: the check below runs whether or not the flush worked.
                flushed = sys::sync_folder(&dir);
                Ok(())
            },
        )?;
        before_check();
        self.verify_inside(&target)?;
        // Last, after the path was judged: a swap that was undone again leaves real folders and
        // another file at `target`. It is not nika's, so it stays.
        match (written, private_fs::file_identity(&target)) {
            (Some(written), Ok(found)) if written == found => {}
            _ => return Err(FsError::Escaped),
        }
        flushed?;
        Ok(target)
    }

    /// Checks every folder from the root down to the one the file goes in, making those that are
    /// not there.
    fn ensure_folders(&self, folders: &[&str]) -> Result<(), FsError> {
        let check = |dir: &Path| check_folder(dir, &self.owner, self.primary_gid, true);
        let mut dir = self.root.clone();
        check(&dir)?;
        for part in folders {
            dir.push(part);
            match check(&dir) {
                Err(FsError::Io(io::ErrorKind::NotFound)) => {
                    sys::create_folder(&dir)?;
                    check(&dir)?;
                }
                checked => checked?,
            }
        }
        Ok(())
    }

    /// Checks that `target` is below the root: every folder on the way is a folder (on Windows
    /// also the user's) and the target resolves inside. A link at `target` is not inside on
    /// Windows, and on Unix when it leads out. When the check fails, what is at `target` is
    /// removed (a link, not what it leads to), as far as that can be done; a folder is never
    /// removed.
    ///
    /// # Errors
    ///
    /// [`FsError::Escaped`].
    pub fn verify_inside(&self, target: &Path) -> Result<(), FsError> {
        sys::remove_unless_inside(&self.root, target, &self.owner)
    }
}

/// Whether the path `real`, as Windows gives it for an open handle, is below the folder `root`.
/// Both may carry the verbatim prefix, and case does not count.
#[cfg(any(windows, test))]
fn is_below(real: &str, root: &str) -> bool {
    let root = key_text(root, NameRules::Windows);
    // A drive's root ends in the separator, every other folder does not.
    key_text(real, NameRules::Windows)
        .strip_prefix(root.trim_end_matches('\\'))
        .and_then(|rest| rest.strip_prefix('\\'))
        .is_some_and(|below| !below.is_empty())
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

#[cfg(test)]
mod tests;
