//! The files of an edit, over the checked reads, writes and backups of `nika-platform`.

use std::path::Path;
use std::sync::Arc;

use nika_claude::front_matter::{self, Header};
use nika_claude::skills::edit_reason;
use nika_kernel::ids::ProjectKey;
use nika_platform::backup::{
    BACKUP_KEEP, backup_bytes, backup_stamp, begin_backup, drop_backup, prune_backups,
};
use nika_platform::paths::Paths;
use nika_platform::private_fs::FsError;
use nika_platform::project_fs::{NewFile, ProjectRoot};
use nika_platform::sha::sha256_hex;
use nika_platform::user::Owner;

use crate::features::extensions::domain::edit::TEXT_MAX;
use crate::features::extensions::domain::{FileRefusal, Judged, ProjectFiles, ReadProblem};
use crate::shared::clock::Clock;

/// The files of the projects of this machine and their backups in nika's state folder.
pub(crate) struct OsProjectFiles {
    paths: Paths,
    owner: Owner,
    clock: Arc<dyn Clock>,
}

impl OsProjectFiles {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 15 of E3.2 wires the plugins' ops")
    )]
    pub(crate) fn new(paths: Paths, owner: Owner, clock: Arc<dyn Clock>) -> Self {
        Self {
            paths,
            owner,
            clock,
        }
    }

    fn open(&self, root: &Path) -> Result<ProjectRoot, ReadProblem> {
        ProjectRoot::open(root, &self.owner).map_err(problem)
    }
}

impl ProjectFiles for OsProjectFiles {
    fn judge(&self, text: &str) -> Judged {
        let has_description = match front_matter::parse(text) {
            Header::Fields(fields) => fields
                .get("description")
                .is_some_and(|value| !value.trim().is_empty()),
            Header::None | Header::Unclosed => false,
        };
        Judged {
            reason: edit_reason(text),
            has_description,
        }
    }

    fn digest(&self, bytes: &[u8]) -> String {
        sha256_hex(bytes)
    }

    fn read(&self, root: &Path, rel: &str) -> Result<Vec<u8>, ReadProblem> {
        let max = u64::try_from(TEXT_MAX).unwrap_or(u64::MAX);
        self.open(root)?.read(rel, max).map_err(problem)
    }

    fn backup(&self, key: &ProjectKey, rel: &str, bytes: &[u8]) -> Result<String, ReadProblem> {
        let dir = self.paths.backups_dir(key);
        let stamp = backup_stamp(self.clock.unix_ms() / 1000);
        let set = begin_backup(&dir, &stamp, &self.owner).map_err(problem)?;
        let name = set.file_name().and_then(|name| name.to_str());
        let name = name.ok_or(ReadProblem::Unavailable)?.to_owned();
        if let Err(error) = backup_bytes(bytes, &set, rel, &self.owner) {
            // Best effort: an empty set would push a real backup out later.
            let _ = drop_backup(&dir, &name, &self.owner);
            return Err(problem(error));
        }
        Ok(name)
    }

    fn drop_backup(&self, key: &ProjectKey, set: &str) -> Result<(), ReadProblem> {
        drop_backup(&self.paths.backups_dir(key), set, &self.owner).map_err(problem)
    }

    fn write(&self, root: &Path, rel: &str, bytes: &[u8]) -> Result<(), ReadProblem> {
        let written = self.open(root)?.write(rel, bytes, NewFile::Shared);
        written.map(drop).map_err(problem)
    }

    fn prune(&self, key: &ProjectKey, current: &str) -> Result<(), ReadProblem> {
        let dir = self.paths.backups_dir(key);
        prune_backups(&dir, BACKUP_KEEP, current, &self.owner)
            .map(drop)
            .map_err(problem)
    }
}

/// What an error of the file layer means here.
fn problem(error: FsError) -> ReadProblem {
    let refusal = match error {
        FsError::Link => FileRefusal::Link,
        FsError::NotRegular => FileRefusal::NotRegular,
        FsError::NotADir => FileRefusal::NotAFolder,
        FsError::ForeignOwner => FileRefusal::ForeignOwner,
        FsError::LooseMode => FileRefusal::LooseMode,
        FsError::TooLarge => FileRefusal::TooLarge,
        FsError::Escaped => FileRefusal::Escaped,
        FsError::BadName => FileRefusal::BadName,
        FsError::Io(std::io::ErrorKind::NotFound) => return ReadProblem::Missing,
        FsError::Io(_) | FsError::Exists => return ReadProblem::Unavailable,
    };
    ReadProblem::Refused(refusal)
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use super::*;

    #[test]
    fn pos_every_refusal_of_the_file_layer_keeps_its_meaning() {
        let refused = ReadProblem::Refused;
        for (error, expected) in [
            (FsError::Link, refused(FileRefusal::Link)),
            (FsError::NotRegular, refused(FileRefusal::NotRegular)),
            (FsError::NotADir, refused(FileRefusal::NotAFolder)),
            (FsError::ForeignOwner, refused(FileRefusal::ForeignOwner)),
            (FsError::LooseMode, refused(FileRefusal::LooseMode)),
            (FsError::TooLarge, refused(FileRefusal::TooLarge)),
            (FsError::Escaped, refused(FileRefusal::Escaped)),
            (FsError::BadName, refused(FileRefusal::BadName)),
        ] {
            assert_eq!(problem(error), expected, "{error:?}");
        }
    }

    #[test]
    fn neg_only_a_missing_path_is_missing() {
        assert_eq!(
            problem(FsError::Io(ErrorKind::NotFound)),
            ReadProblem::Missing
        );
        for error in [
            FsError::Io(ErrorKind::PermissionDenied),
            FsError::Io(ErrorKind::StorageFull),
            FsError::Exists,
        ] {
            assert_eq!(problem(error), ReadProblem::Unavailable, "{error:?}");
        }
    }
}
