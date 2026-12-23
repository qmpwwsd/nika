//! A write of one of nika's own files in the config folder.
//!
//! A write that landed is not reported as failed: when only the sync of the folder fails after
//! the rename, the file holds the new content already, and the write counts as done. After a
//! power loss the old content can be back.

use std::path::Path;

use nika_platform::private_fs::{FsError, write_private_atomic};
use nika_platform::safe_read::read_bounded;
use nika_platform::user::Owner;

/// Writes `bytes` as the file `name` of `dir`, private to the user.
///
/// # Errors
///
/// The error of the write, unless the file holds `bytes` all the same.
pub(crate) fn write_own_file(
    dir: &Path,
    name: &str,
    bytes: &[u8],
    owner: &Owner,
) -> Result<(), FsError> {
    let written = write_private_atomic(dir, name, bytes, owner);
    judged(written, &dir.join(name), bytes, owner)
}

/// What a write of `bytes` to `path` that gave `written` comes to.
fn judged(
    written: Result<(), FsError>,
    path: &Path,
    bytes: &[u8],
    owner: &Owner,
) -> Result<(), FsError> {
    let Err(error) = written else {
        return Ok(());
    };
    // A file that is longer than what was sent is not read: it cannot hold the same bytes.
    let max = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    match read_bounded(path, max, owner) {
        Ok(found) if found == bytes => Ok(()),
        _ => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;

    use super::*;

    const SENT: &[u8] = b"the new content\n";

    /// [`judged`] for a write that failed, over a file that holds `found`.
    fn after_a_failed_write(found: Option<&[u8]>) -> Result<(), FsError> {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("file.json");
        if let Some(found) = found {
            fs::write(&path, found).unwrap();
        }
        let failed = Err(FsError::Io(io::ErrorKind::Other));
        judged(failed, &path, SENT, &current_owner().unwrap())
    }

    #[test]
    fn pos_a_failed_write_that_left_the_sent_bytes_counts_as_done() {
        assert_eq!(after_a_failed_write(Some(SENT)), Ok(()));
    }

    #[test]
    fn neg_a_failed_write_over_other_no_or_longer_content_keeps_its_error() {
        let longer = [SENT, b"x"].concat();
        for found in [
            Some(&b"the old content\n"[..]),
            Some(&SENT[1..]),
            Some(&longer[..]),
            None,
        ] {
            assert_eq!(
                after_a_failed_write(found),
                Err(FsError::Io(io::ErrorKind::Other)),
                "{found:?}"
            );
        }
    }

    #[test]
    fn pos_a_write_that_succeeded_reads_nothing() {
        let tmp = TempDir::new().unwrap();
        let no_file = tmp.path().join("file.json");

        assert_eq!(
            judged(Ok(()), &no_file, SENT, &current_owner().unwrap()),
            Ok(())
        );
    }

    #[test]
    fn pos_an_own_file_holds_what_was_written() {
        let tmp = TempDir::new().unwrap();
        let owner = current_owner().unwrap();

        write_own_file(tmp.path(), "file.json", SENT, &owner).unwrap();

        assert_eq!(fs::read(tmp.path().join("file.json")).unwrap(), SENT);
    }

    #[test]
    fn neg_an_own_file_in_a_missing_folder_is_an_error() {
        let tmp = TempDir::new().unwrap();
        let owner = current_owner().unwrap();

        assert!(write_own_file(&tmp.path().join("no"), "file.json", SENT, &owner).is_err());
    }
}
