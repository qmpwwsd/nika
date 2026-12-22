//! The one store of `config.json`: it validates the file on load, writes it under a lock and
//! never replaces a file it cannot use.
//!
//! The file is one JSON object of version 2. Each feature owns some of its top-level keys through a
//! [`Section`], which `compose.rs` registers, so the store names no feature.
//!
//! A missing file, and a file nika cannot use (a link, a foreign owner, a file over
//! [`CONFIG_MAX`], something that is not a JSON object, an unknown version), loads as the
//! defaults. Every write over an unusable file is refused until the user fixes or removes it.
//!
//! A JSON object with no version is a 0.x file. Loading it carries it over: a byte copy of it
//! goes to a new folder below the state folder, then version 2 is written over it. What could not
//! be carried over is told again by every later load of this process. When the copy or the write
//! fails, no 0.x file is tried again until the process ends: each one loads as
//! [`FileState::MigrationFailed`] and every write over it is refused. A file the user fixed,
//! replaced or removed since then is judged as what it is now.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::text::clean;
use nika_platform::backup::{backup_stamp, begin_backup};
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
const NOT_MIGRATED: &str = "config.json from nika 0.x could not be copied or rewritten; it was \
                            left as it is";

/// What the user is told once, after a 0.x file with settings that no longer exist was carried
/// over.
pub(crate) const MIGRATION_NOTICE: &str = "Your nika 0.x settings were carried over. Fit and \
                                           pane placement no longer exist and were removed.";

/// What the user is told after a 0.x file that could not be carried over whole.
const MIGRATION_LOSS_NOTICE: &str = "Some nika 0.x settings could not be carried over; the \
                                     warnings name them. The old file is kept in the migration \
                                     folder of nika's state folder.";

/// The most warnings that are given one by one.
const WARNINGS_MAX: usize = 50;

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
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// The file was a 0.x file and this load carried it over.
    Migrated {
        /// The byte copy of the 0.x file.
        copy: PathBuf,
        /// The settings that no longer exist and were left out, each once.
        dropped: Vec<&'static str>,
    },
    /// The file is a 0.x file, and it, or one earlier in this process, could not be carried over.
    MigrationFailed,
}

impl FileState {
    /// The warning of a file nika cannot use.
    const fn warning(&self) -> Option<&'static str> {
        match self {
            Self::Missing | Self::Read | Self::Migrated { .. } => None,
            Self::Garbage => Some(GARBAGE),
            Self::Unreadable(_) => Some(UNREADABLE),
            Self::Oversize => Some(OVERSIZE),
            Self::UnknownVersion => Some(UNKNOWN_VERSION),
            Self::MigrationFailed => Some(NOT_MIGRATED),
        }
    }

    /// Why a write over the file is refused, if it is.
    fn refuses_write(&self) -> Option<ErrorBody> {
        match self {
            Self::Missing | Self::Read | Self::Migrated { .. } => None,
            Self::Oversize => Some(conflict(ConflictReason::ConfigFull, None)),
            Self::Garbage | Self::Unreadable(_) | Self::UnknownVersion | Self::MigrationFailed => {
                Some(refusal(ErrorCode::Unavailable))
            }
        }
    }
}

/// What the store remembers for as long as it lives; its lock guards it.
#[derive(Debug, Default)]
struct Memory {
    /// A 0.x file could not be carried over, and no 0.x file is tried again.
    failed: bool,
    /// A migration left a setting out.
    dropped_some: bool,
    /// The capped warnings of the latest migration: what it could not carry over.
    lost: Vec<String>,
}

/// What one read of the file gave.
struct Found {
    state: FileState,
    /// Empty unless the file was read.
    object: Map<String, Value>,
    /// The bytes of the file, when it has no version.
    old: Option<Vec<u8>>,
}

impl Found {
    fn without_object(state: FileState) -> Self {
        Self {
            state,
            object: Map::new(),
            old: None,
        }
    }
}

/// What the file holds, as the sections read it.
#[derive(Debug)]
pub(crate) struct Loaded {
    /// The keys of every section, every value valid.
    pub(crate) doc: Map<String, Value>,
    /// What was dropped or replaced, and why a file was not used: first what a migration of this
    /// process could not carry over, then this read's own. Each of the two is at most
    /// [`WARNINGS_MAX`] lines and then one that counts its rest.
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
    /// Names the folder of a migration's copy.
    clock: Arc<dyn Clock>,
    /// The folder of the copies of 0.x files.
    copies: PathBuf,
    /// Held for each load and each update, so that two changes cannot lose one another and a
    /// migration runs once.
    lock: Mutex<Memory>,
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
            copies: paths.migration_dir(),
            lock: Mutex::new(Memory::default()),
        }
    }

    /// The file as the sections read it, carried over first when it is a 0.x file. It never
    /// fails: a file nika cannot use gives the defaults, one warning and the state that says why.
    pub(crate) fn load(&self) -> Loaded {
        self.load_held(&mut self.hold())
    }

    /// What the user is to be told once about a migration this process made.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 9 of E2.2 answers them in settings.get")
    )]
    pub(crate) fn notices(&self) -> Vec<&'static str> {
        let memory = self.hold();
        [
            (memory.dropped_some, MIGRATION_NOTICE),
            (!memory.lost.is_empty(), MIGRATION_LOSS_NOTICE),
        ]
        .into_iter()
        .filter_map(|(holds, notice)| holds.then_some(notice))
        .collect()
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
    /// `unavailable` for a file that is garbage, unreadable or of an unknown version, for a 0.x
    /// file that was not carried over because this or an earlier try failed, or when the write
    /// fails; `conflict` with
    /// `config-full` for a file that is or would be over [`CONFIG_MAX`]; `invalid` when the
    /// changed document holds something the sections would drop or replace; and the error of
    /// `change`, as it is.
    pub(crate) fn update(&self, change: &Change<'_>) -> Result<Map<String, Value>, ErrorBody> {
        let mut memory = self.hold();
        let Loaded { doc, state, .. } = self.load_held(&mut memory);
        if let Some(error) = state.refuses_write() {
            return Err(error);
        }
        let mut changed = doc.clone();
        change(&mut changed)?;
        if changed == doc {
            return Ok(doc);
        }
        let mut warnings = Vec::new();
        let (valid, _) = self.normalize(&changed, false, &mut warnings);
        if !warnings.is_empty() {
            return Err(ErrorBody {
                detail: Some(json!({"warnings": capped(warnings)})),
                ..refusal(ErrorCode::Invalid)
            });
        }
        self.write(&valid)?;
        Ok(valid)
    }

    /// The lock. One poisoned by a panic is taken over: the file is read again each time.
    fn hold(&self) -> MutexGuard<'_, Memory> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// [`load`](Self::load) for a caller that holds the lock, whose `memory` it is.
    fn load_held(&self, memory: &mut Memory) -> Loaded {
        let found = self.read();
        let mut lines = Vec::new();
        let (doc, dropped) = self.normalize(&found.object, found.old.is_some(), &mut lines);
        // Taken before a migration replaces them: the load that migrates gives its own once.
        let mut told = memory.lost.clone();
        let state = match found.old {
            None => found.state,
            Some(_) if memory.failed => FileState::MigrationFailed,
            Some(bytes) => {
                if let Some(copy) = self.migrate(&bytes, &doc) {
                    memory.dropped_some |= !dropped.is_empty();
                    memory.lost = capped(lines.clone());
                    told.clear();
                    FileState::Migrated { copy, dropped }
                } else {
                    memory.failed = true;
                    FileState::MigrationFailed
                }
            }
        };
        let mut warnings: Vec<String> = state.warning().map(str::to_owned).into_iter().collect();
        warnings.append(&mut lines);
        told.extend(capped(warnings));
        Loaded {
            doc,
            warnings: told,
            state,
        }
    }

    /// Keeps a byte copy of the 0.x file and writes `doc` over it, and gives the copy's path.
    /// `None` when either step fails. The file is then as it was, but for one case: when the sync
    /// of the folder fails after the rename, it is version 2 already, and the copy exists.
    fn migrate(&self, old: &[u8], doc: &Map<String, Value>) -> Option<PathBuf> {
        let stamp = backup_stamp(self.clock.unix_ms() / 1000);
        let set = begin_backup(&self.copies, &stamp, &self.owner).ok()?;
        write_private_atomic(&set, FILE_NAME, old, &self.owner).ok()?;
        self.write(doc).ok()?;
        Some(set.join(FILE_NAME))
    }

    /// What is at the path.
    fn read(&self) -> Found {
        let bytes = match read_bounded(&self.file, CONFIG_MAX, &self.owner) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Found::without_object(match error {
                    FsError::Io(io::ErrorKind::NotFound) => FileState::Missing,
                    FsError::TooLarge => FileState::Oversize,
                    other => FileState::Unreadable(other),
                });
            }
        };
        let Ok(object) = serde_json::from_slice::<Map<String, Value>>(&bytes) else {
            return Found::without_object(FileState::Garbage);
        };
        let old = match object.get(VERSION_KEY) {
            None => Some(bytes),
            Some(version) if version.as_u64() == Some(CONFIG_VERSION) => None,
            Some(_) => return Found::without_object(FileState::UnknownVersion),
        };
        Found {
            state: FileState::Read,
            object,
            old,
        }
    }

    /// Every section's reading of `raw`, and the names the sections dropped, each once, in the
    /// order first seen. The warnings of the sections come in section order, then one for each
    /// key no section knows and each dropped name, in byte order. The names a 0.x file (`old`)
    /// gives are no warnings: the migration notice says them.
    fn normalize(
        &self,
        raw: &Map<String, Value>,
        old: bool,
        warnings: &mut Vec<String>,
    ) -> (Map<String, Value>, Vec<&'static str>) {
        let mut doc = Map::new();
        let mut all = Vec::new();
        for section in &self.sections {
            doc.extend(section.normalize(raw, warnings, &mut all));
        }
        let mut dropped = Vec::new();
        for name in all {
            if !dropped.contains(&name) {
                dropped.push(name);
            }
        }
        let mut unknown: Vec<&str> = raw
            .keys()
            .map(String::as_str)
            .filter(|key| !(self.knows(key) || old && dropped.contains(key)))
            .collect();
        if !old {
            unknown.extend(&dropped);
        }
        unknown.sort_unstable();
        unknown.dedup();
        warnings.extend(unknown.into_iter().map(|key| {
            let shown = clean(key, KEY_SHOWN_MAX).unwrap_or_else(|| "?".to_owned());
            format!("unknown key {shown} dropped")
        }));
        (doc, dropped)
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

/// `lines`, or its first [`WARNINGS_MAX`] and one line that counts the rest.
fn capped(mut lines: Vec<String>) -> Vec<String> {
    if lines.len() > WARNINGS_MAX {
        let rest = lines.len() - WARNINGS_MAX;
        lines.truncate(WARNINGS_MAX);
        lines.push(format!("and {rest} more problems in config.json"));
    }
    lines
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
