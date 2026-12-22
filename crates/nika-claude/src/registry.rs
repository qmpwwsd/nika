//! Claude's session registry: `<claude dir>/sessions/<pid>.json`, one file per running process.
//!
//! Only files named `<digits>.json` are opened (rule 4), each through the safe read (rule 9). Every
//! field is checked: a file without a usable `pid` and `sessionId` is skipped and counted, and any
//! other field of the wrong type is left out.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::Path;

use nika_kernel::ids::SessionId;
use nika_platform::private_fs::FsError;
use nika_platform::safe_read::{is_real_dir, read_bounded};
use nika_platform::user::Owner;
use serde_json::{Map, Value};

use crate::dirs::ClaudeDir;

/// The most bytes of a registry file.
pub const REGISTRY_FILE_MAX: u64 = 65_536;

/// The most registry files read, the first by name: an agent can fill the folder.
pub const REGISTRY_FILES_MAX: usize = 1024;

/// A time in Unix milliseconds counts only below this, the end of the calendar of 0.x.
const TIME_END: u64 = 8_640_000_000_000_000;

/// The most characters of a job id.
const JOB_ID_MAX: usize = 64;

/// What one registry file says about a process.
///
/// Every `String` here is raw text that an agent can write: `clean()` it before it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    /// The process id the file holds. The file's name is not trusted.
    pub pid: u32,
    /// The session the process runs.
    pub session: SessionId,
    /// The folder the session runs in, raw.
    pub cwd: Option<String>,
    /// The session's name, raw.
    pub name: Option<String>,
    /// The user gave the name (`nameSource` is `user`).
    pub name_by_user: bool,
    /// What Claude says it is doing, raw.
    pub status: Option<String>,
    /// A background job (`kind` is `bg`).
    pub background: bool,
    /// The job this process is.
    pub job: Option<JobId>,
    /// The job this process handed its session to.
    pub parked_job: Option<JobId>,
    /// Claude's version, raw.
    pub version: Option<String>,
    /// When the session started, Unix milliseconds.
    pub started_at: Option<u64>,
    /// When the file was last written, Unix milliseconds.
    pub updated_at: Option<u64>,
    /// When the process started, in Claude's own words, raw.
    pub proc_start: Option<String>,
    /// The id of the session on claude.ai, raw: check it as an id before it is used, in a link
    /// above all. `clean()` is not that check.
    pub bridge: Option<String>,
}

/// The id of a background job: 1 to 64 of `A-Za-z0-9_-`. It is only compared for equality.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobId(String);

impl JobId {
    /// `text` as a job id, or `None` when it is not one.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
        ((1..=JOB_ID_MAX).contains(&text.len()) && text.bytes().all(allowed))
            .then(|| Self(text.to_owned()))
    }
}

/// The registry as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registry {
    /// The entries, in the order of their file names.
    pub entries: Vec<RegistryEntry>,
    /// Files with a registry name that gave no entry, or that are past [`REGISTRY_FILES_MAX`].
    pub skipped: u32,
    /// The `sessions` folder is there, is no link, and could be listed.
    pub readable: bool,
}

/// What one file gave.
enum Read {
    Entry(Box<RegistryEntry>),
    /// Claude removes a session's file when it ends: gone since the listing.
    Gone,
    Bad,
}

/// Reads the registry of `dir`, only files `owner` owns. A folder or a file that cannot be read
/// shows in [`Registry::readable`] and [`Registry::skipped`].
#[must_use]
pub fn read_registry(dir: &ClaudeDir, owner: &Owner) -> Registry {
    let mut registry = Registry {
        entries: Vec::new(),
        skipped: 0,
        readable: false,
    };
    let sessions = dir.sessions();
    if !is_real_dir(&sessions) {
        return registry;
    }
    let Ok(listing) = fs::read_dir(&sessions) else {
        return registry;
    };
    registry.readable = true;
    let mut names: Vec<_> = listing
        .filter_map(Result::ok)
        .map(|item| item.file_name())
        .filter(|name| is_registry_name(name))
        .collect();
    names.sort();
    let over = names.len().saturating_sub(REGISTRY_FILES_MAX);
    registry.skipped = u32::try_from(over).unwrap_or(u32::MAX);
    names.truncate(REGISTRY_FILES_MAX);
    for name in names {
        match read_one(&sessions.join(name), owner) {
            Read::Entry(entry) => registry.entries.push(*entry),
            Read::Gone => {}
            Read::Bad => registry.skipped = registry.skipped.saturating_add(1),
        }
    }
    registry
}

/// `<digits>.json`, nothing else: the `*.key` files beside them are never opened.
fn is_registry_name(name: &OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_suffix(".json"))
        .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
}

fn read_one(path: &Path, owner: &Owner) -> Read {
    match read_bounded(path, REGISTRY_FILE_MAX, owner) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .ok()
            .and_then(|value| entry_of(&value))
            .map_or(Read::Bad, |entry| Read::Entry(Box::new(entry))),
        Err(FsError::Io(io::ErrorKind::NotFound)) => Read::Gone,
        Err(_) => Read::Bad,
    }
}

/// The entry `value` holds; `None` without a usable `pid` and `sessionId`.
fn entry_of(value: &Value) -> Option<RegistryEntry> {
    let fields = value.as_object()?;
    let pid = u32::try_from(fields.get("pid")?.as_u64()?).ok()?;
    let session = fields.get("sessionId")?.as_str()?.to_ascii_lowercase();
    Some(RegistryEntry {
        pid: (pid > 0).then_some(pid)?,
        session: SessionId::parse(&session).ok()?,
        cwd: text(fields, "cwd"),
        name: text(fields, "name"),
        name_by_user: text(fields, "nameSource").as_deref() == Some("user"),
        status: text(fields, "status"),
        background: text(fields, "kind").as_deref() == Some("bg"),
        job: text(fields, "jobId").and_then(|id| JobId::parse(&id)),
        parked_job: text(fields, "parkedJobId").and_then(|id| JobId::parse(&id)),
        version: text(fields, "version"),
        started_at: time(fields, "startedAt"),
        updated_at: time(fields, "updatedAt"),
        proc_start: text(fields, "procStart"),
        bridge: text(fields, "bridgeSessionId"),
    })
}

/// The non-empty string of `key`.
fn text(fields: &Map<String, Value>, key: &str) -> Option<String> {
    fields
        .get(key)?
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// The time of `key`: an integer above 0 and below [`TIME_END`].
fn time(fields: &Map<String, Value>, key: &str) -> Option<u64> {
    fields
        .get(key)?
        .as_u64()
        .filter(|&ms| ms > 0 && ms < TIME_END)
}

#[cfg(test)]
mod tests;
