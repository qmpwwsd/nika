//! Test folders for every crate (test builds only): one short, private folder per test. On Windows
//! also the prober of the hardening tests.

#[cfg(windows)]
pub mod windows;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// How often [`TempDir::new`] retries when the name it picked is already taken.
const RETRIES: u32 = 16;

/// A new folder directly under the system temp folder (or under a parent the test names), removed
/// with its content on drop.
///
/// On Unix only the user can read it. The name is short on purpose: a socket path below it must
/// stay within the Unix limit.
#[derive(Debug)]
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Creates a folder named `n` plus 8 hex digits directly under the system temp folder.
    ///
    /// # Errors
    ///
    /// Returns the error of the folder creation, `AlreadyExists` when every retry found its name
    /// taken.
    pub fn new() -> io::Result<Self> {
        Self::new_in(&std::env::temp_dir())
    }

    /// Creates a folder named `n` plus 8 hex digits directly under `parent`, for a test that
    /// needs a parent the system temp folder is not (on Linux `/tmp` is writable by everyone, so
    /// a check of the folder chain refuses it). Never creates `parent`.
    ///
    /// # Errors
    ///
    /// Returns the error of the folder creation (`NotFound` when `parent` does not exist),
    /// `AlreadyExists` when every retry found its name taken.
    pub fn new_in(parent: &Path) -> io::Result<Self> {
        let mut retries = 0;
        loop {
            let path = parent.join(next_name());
            match create_private(&path) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && retries < RETRIES => {
                    retries += 1;
                }
                created => return created.map(|()| Self { path }),
            }
        }
    }

    /// The folder's path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Best effort: `drop` cannot report, and a leftover folder under temp is harmless.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// `n` plus 8 hex digits, mixed from the process id, a counter and the clock's nanoseconds.
fn next_name() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    // An odd multiplier spreads the counter over all 32 bits and keeps its values distinct.
    let count = COUNTER
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_mul(0x9E37_79B9);
    format!(
        "n{:08x}",
        std::process::id().rotate_left(16) ^ count ^ nanos
    )
}

/// Creates `path`, private to the user from the start. Never creates parent folders.
#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;

    std::fs::DirBuilder::new().mode(0o700).create(path)
}

/// Creates `path`. Never creates parent folders.
#[cfg(not(unix))]
fn create_private(path: &Path) -> io::Result<()> {
    std::fs::create_dir(path)
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::TempDir;

    #[test]
    fn pos_temp_dir_is_short_private_and_removed_on_drop() {
        let t = TempDir::new().unwrap();
        let p = t.path().to_path_buf();
        assert_eq!(p.parent().unwrap(), std::env::temp_dir().as_path());
        let name = p.file_name().unwrap().to_str().unwrap();
        assert!(
            name.len() == 9
                && name.starts_with('n')
                && name[1..].bytes().all(|b| b.is_ascii_hexdigit())
        );
        #[cfg(unix)]
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o700
        );
        drop(t);
        assert!(!p.exists());
    }

    #[test]
    fn pos_a_temp_dir_made_in_a_given_parent_sits_there_is_private_and_removed_on_drop() {
        let parent = TempDir::new().unwrap();
        let made = TempDir::new_in(parent.path()).unwrap();
        let path = made.path().to_path_buf();
        assert_eq!(path.parent().unwrap(), parent.path());
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(
            name.len() == 9
                && name.starts_with('n')
                && name[1..].bytes().all(|b| b.is_ascii_hexdigit())
        );
        #[cfg(unix)]
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        drop(made);
        assert!(!path.exists());
        assert!(parent.path().exists(), "only its own folder is removed");
    }

    #[test]
    fn neg_a_parent_that_does_not_exist_is_an_error_and_creates_nothing() {
        let base = TempDir::new().unwrap();
        let missing = base.path().join("missing");
        let error = TempDir::new_in(&missing).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        assert!(!missing.exists(), "the parent is never created");
        assert_eq!(
            std::fs::read_dir(base.path()).unwrap().count(),
            0,
            "nothing was made beside it either"
        );
    }

    #[test]
    fn pos_two_temp_dirs_differ() {
        assert_ne!(
            TempDir::new().unwrap().path(),
            TempDir::new().unwrap().path()
        );
    }
}
