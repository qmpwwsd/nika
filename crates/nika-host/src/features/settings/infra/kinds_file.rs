//! `kinds.json`, the user's own agent kinds. A file nika cannot use lists none of them and is
//! never replaced (D-8, D-9).

use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_platform::paths::Paths;
use nika_platform::private_fs::FsError;
use nika_platform::safe_read::read_bounded;
use nika_platform::user::Owner;
use serde::Serialize;
use serde_json::Value;

use crate::features::settings::domain::kinds::{KINDS_FILE_MAX, Kind, kinds_from};
use crate::shared::log::{OnWriteFailed, OwnFile};
use crate::shared::own_file::write_own_file;
use crate::shared::pipeline::refusal;

/// The name of the file, in the config folder.
const FILE_NAME: &str = "kinds.json";

/// The version of the file.
const VERSION: u64 = 1;

const UNUSABLE: &str = "kinds.json could not be used; only the built-in kinds are listed and \
                        nothing is saved until you fix or remove the file";

/// What a load found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KindsState {
    /// There is no file.
    Missing,
    /// The file was read.
    Read,
    /// The file cannot be used, and nothing is written over it.
    Refused,
}

/// The file as it is written.
#[derive(Serialize)]
struct OnDisk<'a> {
    version: u64,
    kinds: &'a [Kind],
}

/// Reads and writes `kinds.json`.
pub(crate) struct KindsFile {
    path: PathBuf,
    config_dir: PathBuf,
    owner: Owner,
    /// Held by a save from its load to its write.
    lock: Mutex<()>,
    on_failed: OnWriteFailed,
}

impl KindsFile {
    pub(crate) fn new(paths: &Paths, owner: Owner, on_failed: OnWriteFailed) -> Self {
        Self {
            on_failed,
            path: paths.kinds_file(),
            config_dir: paths.config.clone(),
            owner,
            lock: Mutex::new(()),
        }
    }

    /// The user's kinds, the warnings of the file and what was found.
    pub(crate) fn load(&self) -> (Vec<Kind>, Vec<String>, KindsState) {
        let refused = || (Vec::new(), vec![UNUSABLE.to_owned()], KindsState::Refused);
        let bytes = match read_bounded(&self.path, KINDS_FILE_MAX, &self.owner) {
            Ok(bytes) => bytes,
            Err(FsError::Io(io::ErrorKind::NotFound)) => {
                return (Vec::new(), Vec::new(), KindsState::Missing);
            }
            Err(_) => return refused(),
        };
        let Ok(doc) = serde_json::from_slice::<Value>(&bytes) else {
            return refused();
        };
        let version = doc.get("version").and_then(Value::as_u64);
        if version != Some(VERSION) || !doc.get("kinds").is_some_and(Value::is_array) {
            return refused();
        }
        let mut warnings = Vec::new();
        let kinds = kinds_from(&doc, &mut warnings);
        (kinds, warnings, KindsState::Read)
    }

    /// Writes `kinds` as the whole list, private to the user.
    ///
    /// # Errors
    ///
    /// `unavailable` for a file that cannot be used, which stays as it is, and for a write that
    /// fails.
    pub(crate) fn save(&self, kinds: &[Kind]) -> Result<(), ErrorBody> {
        let _held = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        if self.load().2 == KindsState::Refused {
            return Err(refusal(ErrorCode::Unavailable));
        }
        let on_disk = OnDisk {
            version: VERSION,
            kinds,
        };
        let mut bytes =
            serde_json::to_vec_pretty(&on_disk).map_err(|_| refusal(ErrorCode::Internal))?;
        bytes.push(b'\n');
        write_own_file(&self.config_dir, FILE_NAME, &bytes, &self.owner).map_err(|error| {
            (self.on_failed)(OwnFile::Kinds, &error);
            refusal(ErrorCode::Unavailable)
        })
    }
}

#[cfg(test)]
mod tests;
