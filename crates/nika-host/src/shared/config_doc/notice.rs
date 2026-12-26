//! The notice of a migration, which has to outlive the host that made it: `notice.json` in the
//! migration folder, kept until the app says it has shown it.
//!
//! The file is agent-writable, so it is read through the safe reader and its text is cleaned. A
//! file nika cannot use still says that there was a migration, with no detail.

use std::fs;
use std::io;
use std::path::Path;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::text::clean;
use nika_platform::private_fs::FsError;
use nika_platform::safe_read::{is_real_dir, open_regular, read_bounded};
use nika_platform::user::Owner;
use serde::{Deserialize, Serialize};

use super::{ConfigStore, Memory};
use crate::shared::log::OwnFile;
use crate::shared::own_file::write_own_file;
use crate::shared::pipeline::refusal;

/// What the user is told after a 0.x file with settings that no longer exist was carried over.
pub(crate) const MIGRATION_NOTICE: &str = "Your nika 0.x settings were carried over. Fit and \
                                           pane placement no longer exist and were removed.";

/// What the user is told after a 0.x file that could not be carried over whole.
const MIGRATION_LOSS_NOTICE: &str = "Some nika 0.x settings could not be carried over; the \
                                     warnings name them. The old file is kept in the migration \
                                     folder of nika's state folder.";

/// The name of the file, in the migration folder.
const FILE_NAME: &str = "notice.json";

/// The most bytes the file may have.
const FILE_MAX: u64 = 65_536;

/// The most warnings the file may have: [`super::capped`] gives no more.
const LINES_MAX: usize = super::WARNINGS_MAX + 1;

/// The most characters of a warning. With [`LINES_MAX`] it keeps the file under [`FILE_MAX`].
const LINE_MAX: usize = 256;

/// The version of the file.
const VERSION: u64 = 1;

/// What a migration has to tell the user.
#[derive(Debug, Clone, Default)]
pub(super) struct Notice {
    /// A setting that no longer exists was left out.
    pub(super) dropped: bool,
    /// What could not be carried over.
    pub(super) warnings: Vec<String>,
}

impl Notice {
    /// The notice of a file that says nothing usable.
    fn general() -> Self {
        Self {
            dropped: true,
            warnings: Vec::new(),
        }
    }
}

/// The file as it is written.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OnDisk {
    v: u64,
    dropped: bool,
    warnings: Vec<String>,
}

fn cleaned(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|line| clean(line, LINE_MAX))
        .collect()
}

/// The notice of the file in `dir`, or `None` when there is none.
fn read(dir: &Path, owner: &Owner) -> Option<Notice> {
    // A link or a file where the folder belongs holds no notice of nika's.
    if !is_real_dir(dir) {
        return None;
    }
    let bytes = match read_bounded(&dir.join(FILE_NAME), FILE_MAX, owner) {
        Ok(bytes) => bytes,
        Err(FsError::Io(io::ErrorKind::NotFound)) => return None,
        Err(_) => return Some(Notice::general()),
    };
    Some(match serde_json::from_slice::<OnDisk>(&bytes) {
        Ok(file) if file.v == VERSION && file.warnings.len() <= LINES_MAX => Notice {
            dropped: file.dropped,
            warnings: cleaned(&file.warnings),
        },
        _ => Notice::general(),
    })
}

fn write(dir: &Path, notice: &Notice, owner: &Owner) -> Result<(), FsError> {
    let file = OnDisk {
        v: VERSION,
        dropped: notice.dropped,
        warnings: cleaned(&notice.warnings),
    };
    let bytes = serde_json::to_vec(&file).map_err(|_| FsError::Io(io::ErrorKind::InvalidData))?;
    write_own_file(dir, FILE_NAME, &bytes, owner)
}

/// Removes the file, if it is a regular single-link file of the user. No file is no error.
fn remove(dir: &Path, owner: &Owner) -> Result<(), FsError> {
    if !is_real_dir(dir) {
        return Ok(());
    }
    let path = dir.join(FILE_NAME);
    match open_regular(&path, owner) {
        // Closed before the removal: an open file cannot always be removed on Windows.
        Ok(file) => drop(file),
        Err(FsError::Io(io::ErrorKind::NotFound)) => return Ok(()),
        Err(error) => return Err(error),
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

impl ConfigStore {
    /// What the user is to be told about a migration, until the app has shown it.
    pub(crate) fn notices(&self) -> Vec<String> {
        let Some(notice) = self.current(&self.hold()) else {
            return Vec::new();
        };
        [
            (notice.dropped, MIGRATION_NOTICE),
            (!notice.warnings.is_empty(), MIGRATION_LOSS_NOTICE),
        ]
        .into_iter()
        .filter(|&(holds, _)| holds)
        .map(|(_, text)| text.to_owned())
        .collect()
    }

    /// The app has shown the notices: no host tells them again.
    ///
    /// # Errors
    ///
    /// `unavailable` when what is at the file's path is not a file nika may remove, or cannot be
    /// removed; it stays.
    pub(crate) fn notices_seen(&self) -> Result<(), ErrorBody> {
        let mut memory = self.hold();
        memory.unwritten = None;
        remove(&self.copies, &self.owner).map_err(|_| refusal(ErrorCode::Unavailable))
    }

    /// The notice there is now: the one that could not be written, or else the file's.
    pub(super) fn current(&self, memory: &Memory) -> Option<Notice> {
        memory
            .unwritten
            .clone()
            .or_else(|| read(&self.copies, &self.owner))
    }

    /// Makes `notice` the one that is told, in the file, or in memory when it cannot be written.
    pub(super) fn keep(&self, memory: &mut Memory, notice: Notice) {
        memory.unwritten = None;
        if !notice.dropped && notice.warnings.is_empty() {
            // An old notice that cannot be removed stays, and is told again.
            let _ = remove(&self.copies, &self.owner);
        } else if let Err(error) = write(&self.copies, &notice, &self.owner) {
            (self.on_failed)(OwnFile::Notice, &error);
            memory.unwritten = Some(notice);
        }
    }
}
