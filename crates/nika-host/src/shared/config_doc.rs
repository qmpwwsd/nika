//! The one store of `config.json`: it validates the file on load, writes it under a lock and
//! never replaces a file it cannot use.
//!
//! The file is one JSON object of version 2. Each feature owns some of its top-level keys through a
//! [`Section`], which `compose.rs` registers, so the store names no feature.
//!
//! A missing file, and a file nika cannot use (a link, a foreign owner, a file over
//! [`CONFIG_MAX`], something that is not a JSON object, an unknown version), loads as the
//! defaults. Every write over an unusable file is refused until the user fixes or removes it.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::text::clean;
use nika_platform::paths::Paths;
use nika_platform::private_fs::{FsError, write_private_atomic};
use nika_platform::safe_read::read_bounded;
use nika_platform::user::Owner;
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::{Map, Value, json};

use crate::shared::clock::Clock;
use crate::shared::pipeline::{conflict, refusal};

/// The most bytes `config.json` may have.
pub(crate) const CONFIG_MAX: u64 = 262_144;

/// The version of the file nika writes.
pub(crate) const CONFIG_VERSION: u64 = 2;

/// The key that holds the version.
const VERSION_KEY: &str = "version";

/// The name of the file, in the config folder.
const FILE_NAME: &str = "config.json";

/// The most characters of an unknown key a warning shows.
const KEY_SHOWN_MAX: usize = 40;

const GARBAGE: &str = "config.json is not a JSON object; defaults are used and nothing is saved \
                       until you fix or remove the file";
const UNREADABLE: &str = "config.json could not be read safely; defaults are used and nothing is \
                          saved until you fix or remove the file";
const OVERSIZE: &str = "config.json is over 256 KiB; defaults are used and nothing is saved until \
                        you fix or remove the file";
const UNKNOWN_VERSION: &str = "config.json has a version this nika does not know; defaults are \
                               used and nothing is saved until you fix or remove the file";

/// The part of the file one feature owns.
pub(crate) trait Section: Send + Sync {
    /// The top-level keys it writes, in write order.
    fn keys(&self) -> &'static [&'static str];

    /// 0.x keys it reads but never writes.
    fn legacy(&self) -> &'static [&'static str] {
        &[]
    }

    /// Its keys only, every value valid. Each value it drops or replaces adds one warning; a 0.x
    /// key that no longer exists goes to `dropped` with no warning.
    ///
    /// The store calls it while it holds its lock, which is not re-entrant: it must not call the
    /// store. A warning is a constant, or holds text of the file only as `clean` made it (rule 9).
    fn normalize(
        &self,
        doc: &Map<String, Value>,
        warnings: &mut Vec<String>,
        dropped: &mut Vec<&'static str>,
    ) -> Map<String, Value>;
}

/// What [`ConfigStore::load`] found at the file's path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileState {
    /// There is no file.
    Missing,
    /// The file was read.
    Read,
    /// The file is not a JSON object.
    Garbage,
    /// The file could not be read safely.
    Unreadable(FsError),
    /// The file is over [`CONFIG_MAX`].
    Oversize,
    /// The file has a version this nika does not know.
    UnknownVersion,
}

impl FileState {
    /// The warning of a file nika cannot use.
    const fn warning(self) -> Option<&'static str> {
        match self {
            Self::Missing | Self::Read => None,
            Self::Garbage => Some(GARBAGE),
            Self::Unreadable(_) => Some(UNREADABLE),
            Self::Oversize => Some(OVERSIZE),
            Self::UnknownVersion => Some(UNKNOWN_VERSION),
        }
    }

    /// Why a write over the file is refused, if it is.
    fn refuses_write(self) -> Option<ErrorBody> {
        match self {
            Self::Missing | Self::Read => None,
            Self::Oversize => Some(conflict(ConflictReason::ConfigFull, None)),
            Self::Garbage | Self::Unreadable(_) | Self::UnknownVersion => {
                Some(refusal(ErrorCode::Unavailable))
            }
        }
    }
}

/// What the file holds, as the sections read it.
#[derive(Debug)]
pub(crate) struct Loaded {
    /// The keys of every section, every value valid.
    pub(crate) doc: Map<String, Value>,
    /// What was dropped or replaced, and why a file was not used.
    pub(crate) warnings: Vec<String>,
    /// What was found at the path.
    pub(crate) state: FileState,
}

/// A change [`ConfigStore::update`] makes to the document, or the error that refuses it.
pub(crate) type Change<'a> = dyn Fn(&mut Map<String, Value>) -> Result<(), ErrorBody> + 'a;

/// Reads and writes `config.json`.
pub(crate) struct ConfigStore {
    dir: PathBuf,
    file: PathBuf,
    owner: Owner,
    sections: Vec<Arc<dyn Section>>,
    #[expect(dead_code, reason = "Task 6 of E2.2 names the migration copy with it")]
    clock: Arc<dyn Clock>,
    /// Held for each load and each update, so that two changes cannot lose one another.
    lock: Mutex<()>,
}

impl ConfigStore {
    pub(crate) fn new(
        paths: &Paths,
        owner: Owner,
        sections: Vec<Arc<dyn Section>>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            dir: paths.config.clone(),
            file: paths.config_file(),
            owner,
            sections,
            clock,
            lock: Mutex::new(()),
        }
    }

    /// The file as the sections read it. It never fails: a file nika cannot use gives the
    /// defaults, one warning and the state that says why.
    pub(crate) fn load(&self) -> Loaded {
        let _held = self.hold();
        self.load_held()
    }

    /// Reads the file again, lets `change` alter it and writes it, all under the lock. A change
    /// that leaves the document as it was writes nothing.
    ///
    /// `change` runs while the lock is held, which is not re-entrant: it must not call the store.
    /// A warning it can bring about is a constant, or holds text of the file only as `clean` made
    /// it (rule 9).
    ///
    /// # Errors
    ///
    /// `unavailable` for a file that is garbage, unreadable or of an unknown version, or when the
    /// write fails; `conflict` with `config-full` for a file that is or would be over
    /// [`CONFIG_MAX`]; `invalid` when the changed document holds something the sections would
    /// drop or replace; and the error of `change`, as it is.
    pub(crate) fn update(&self, change: &Change<'_>) -> Result<Map<String, Value>, ErrorBody> {
        let _held = self.hold();
        let Loaded { doc, state, .. } = self.load_held();
        if let Some(error) = state.refuses_write() {
            return Err(error);
        }
        let mut changed = doc.clone();
        change(&mut changed)?;
        if changed == doc {
            return Ok(doc);
        }
        let mut warnings = Vec::new();
        let valid = self.normalize(&changed, &mut warnings);
        if !warnings.is_empty() {
            return Err(ErrorBody {
                detail: Some(json!({"warnings": warnings})),
                ..refusal(ErrorCode::Invalid)
            });
        }
        self.write(&valid)?;
        Ok(valid)
    }

    /// The lock. One poisoned by a panic is taken over: the file is read again each time.
    fn hold(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// [`load`](Self::load) for a caller that holds the lock.
    fn load_held(&self) -> Loaded {
        let (state, raw) = self.read();
        let mut warnings: Vec<String> = state.warning().map(str::to_owned).into_iter().collect();
        let doc = self.normalize(&raw, &mut warnings);
        Loaded {
            doc,
            warnings,
            state,
        }
    }

    /// The state of the file and its object, which is empty unless the file was read.
    fn read(&self) -> (FileState, Map<String, Value>) {
        let bytes = match read_bounded(&self.file, CONFIG_MAX, &self.owner) {
            Ok(bytes) => bytes,
            Err(error) => {
                let state = match error {
                    FsError::Io(io::ErrorKind::NotFound) => FileState::Missing,
                    FsError::TooLarge => FileState::Oversize,
                    other => FileState::Unreadable(other),
                };
                return (state, Map::new());
            }
        };
        let Ok(object) = serde_json::from_slice::<Map<String, Value>>(&bytes) else {
            return (FileState::Garbage, Map::new());
        };
        match object.get(VERSION_KEY) {
            Some(version) if version.as_u64() != Some(CONFIG_VERSION) => {
                (FileState::UnknownVersion, Map::new())
            }
            _ => (FileState::Read, object),
        }
    }

    /// Every section's reading of `raw`. Their warnings come in section order, then one for each
    /// key no section knows and each name a section dropped, in byte order.
    fn normalize(
        &self,
        raw: &Map<String, Value>,
        warnings: &mut Vec<String>,
    ) -> Map<String, Value> {
        let mut doc = Map::new();
        let mut dropped = Vec::new();
        for section in &self.sections {
            doc.extend(section.normalize(raw, warnings, &mut dropped));
        }
        let mut unknown: Vec<&str> = raw
            .keys()
            .map(String::as_str)
            .filter(|key| !self.knows(key))
            .chain(dropped)
            .collect();
        unknown.sort_unstable();
        unknown.dedup();
        warnings.extend(unknown.into_iter().map(|key| {
            let shown = clean(key, KEY_SHOWN_MAX).unwrap_or_else(|| "?".to_owned());
            format!("unknown key {shown} dropped")
        }));
        doc
    }

    /// `key` is the version or one a section writes or reads.
    fn knows(&self, key: &str) -> bool {
        key == VERSION_KEY
            || self
                .sections
                .iter()
                .any(|s| s.keys().contains(&key) || s.legacy().contains(&key))
    }

    /// Writes `doc`, private to the user, unless it is over the cap.
    fn write(&self, doc: &Map<String, Value>) -> Result<(), ErrorBody> {
        let on_disk = OnDisk {
            sections: &self.sections,
            doc,
        };
        let mut bytes =
            serde_json::to_vec_pretty(&on_disk).map_err(|_| refusal(ErrorCode::Internal))?;
        bytes.push(b'\n');
        if u64::try_from(bytes.len()).map_or(true, |len| len > CONFIG_MAX) {
            let detail = json!({"max": CONFIG_MAX});
            return Err(conflict(ConflictReason::ConfigFull, Some(detail)));
        }
        write_private_atomic(&self.dir, FILE_NAME, &bytes, &self.owner)
            .map_err(|_| refusal(ErrorCode::Unavailable))
    }
}

/// The document as it is written: the version, then each section's keys in the order of its
/// [`keys`](Section::keys).
struct OnDisk<'a> {
    sections: &'a [Arc<dyn Section>],
    doc: &'a Map<String, Value>,
}

impl Serialize for OnDisk<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry(VERSION_KEY, &CONFIG_VERSION)?;
        for key in self.sections.iter().flat_map(|section| section.keys()) {
            if let Some(value) = self.doc.get(*key) {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}

#[cfg(test)]
mod tests;
