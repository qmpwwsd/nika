//! `hidden.json` (0.x `src/hidden.js`): `{"v":1,"sessions":{id:{"at":ms}},"groups":{key:{…}}}`,
//! ids, keys and times only. An entry or a file that does not parse hides nothing.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use nika_kernel::ids::{ProjectKey, SessionId};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::features::index::Removed;

/// The most bytes of the file that are read.
pub(crate) const FILE_MAX: u64 = 65_536;
/// The most entries, both kinds together.
pub(crate) const MAX_ENTRIES: usize = 500;
/// How long an entry counts.
pub(crate) const MAX_AGE_MS: u64 = 90 * DAY_MS;
const DAY_MS: u64 = 86_400_000;
/// How far ahead of the clock the time of an entry may be.
const FUTURE_MS: u64 = DAY_MS;

/// What is removed from the list.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Target {
    Session(SessionId),
    Group(ProjectKey),
}

#[derive(Serialize)]
struct At {
    at: u64,
}

/// The file, with its fields in the order they are written.
#[derive(Serialize)]
struct Document<'a> {
    v: u8,
    sessions: BTreeMap<&'a str, At>,
    groups: BTreeMap<&'a str, At>,
}

/// The entries of `bytes` that are well formed, and why anything was left out. Entries past their
/// age or the cap are given too; [`prune`] drops them.
pub(crate) fn parse(bytes: &[u8], now_ms: u64) -> (Removed, Option<&'static str>) {
    let Ok(doc) = serde_json::from_slice::<Value>(bytes) else {
        return (Removed::default(), Some("unreadable"));
    };
    let version = doc.get("v").and_then(Value::as_u64);
    let sessions = doc.get("sessions").and_then(Value::as_object);
    let groups = doc.get("groups").map(Value::as_object);
    let (Some(1), Some(sessions), Some(Some(_)) | None) = (version, sessions, groups) else {
        return (Removed::default(), Some("shape"));
    };
    let mut bad = false;
    let removed = Removed {
        sessions: entries(sessions, SessionId::parse, now_ms, &mut bad),
        groups: groups.flatten().map_or_else(BTreeMap::new, |map| {
            entries(map, ProjectKey::parse, now_ms, &mut bad)
        }),
    };
    (removed, bad.then_some("entries-ignored"))
}

/// The entries of `map` whose name is an id and whose time is a whole number not too far ahead.
/// `bad` is set when one is left out.
fn entries<K: Ord, E>(
    map: &Map<String, Value>,
    id: impl Fn(&str) -> Result<K, E>,
    now_ms: u64,
    bad: &mut bool,
) -> BTreeMap<K, u64> {
    let latest = now_ms.saturating_add(FUTURE_MS);
    map.iter()
        .filter_map(|(name, entry)| {
            let at = entry.get("at").and_then(Value::as_u64);
            let found = id(name).ok().zip(at.filter(|&at| at <= latest));
            *bad |= found.is_none();
            found
        })
        .collect()
}

/// The bytes of the file that holds `removed`.
pub(crate) fn encode(removed: &Removed) -> Vec<u8> {
    let document = Document {
        v: 1,
        sessions: (removed.sessions.iter())
            .map(|(id, &at)| (id.as_str(), At { at }))
            .collect(),
        groups: (removed.groups.iter())
            .map(|(key, &at)| (key.as_str(), At { at }))
            .collect(),
    };
    // Text keys and numbers always encode.
    let mut bytes = serde_json::to_vec(&document).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

/// Removes `target` as of `now_ms`.
pub(crate) fn add(removed: &mut Removed, target: Target, now_ms: u64) {
    match target {
        Target::Session(id) => removed.sessions.insert(id, now_ms),
        Target::Group(key) => removed.groups.insert(key, now_ms),
    };
}

/// Takes the entry of `target` out; whether there was one.
pub(crate) fn drop_one(removed: &mut Removed, target: &Target) -> bool {
    match target {
        Target::Session(id) => removed.sessions.remove(id),
        Target::Group(key) => removed.groups.remove(key),
    }
    .is_some()
}

/// Drops the entries past their age, those of the sessions in `shown` and then the oldest beyond
/// [`MAX_ENTRIES`], never the one of `keep`; the number dropped.
pub(crate) fn prune(
    removed: &mut Removed,
    shown: &BTreeSet<SessionId>,
    now_ms: u64,
    keep: Option<&Target>,
) -> u32 {
    let before = count(removed);
    let fresh = |at: u64| now_ms.saturating_sub(at) <= MAX_AGE_MS;
    removed
        .sessions
        .retain(|id, at| !shown.contains(id) && fresh(*at));
    removed.groups.retain(|_, at| fresh(*at));
    if count(removed) > MAX_ENTRIES {
        keep_newest(removed, keep);
    }
    u32::try_from(before - count(removed)).unwrap_or(u32::MAX)
}

fn count(removed: &Removed) -> usize {
    removed.sessions.len() + removed.groups.len()
}

/// Leaves the [`MAX_ENTRIES`] newest entries of both kinds. The one of `keep` counts as the
/// newest: entries of the file may be dated ahead of the clock.
fn keep_newest(removed: &mut Removed, keep: Option<&Target>) {
    let sessions = std::mem::take(&mut removed.sessions);
    let groups = std::mem::take(&mut removed.groups);
    let mut all: Vec<(u64, Target)> = (sessions.into_iter())
        .map(|(id, at)| (at, Target::Session(id)))
        .chain((groups.into_iter()).map(|(key, at)| (at, Target::Group(key))))
        .collect();
    all.sort_by_key(|(at, target)| (Some(target) != keep, Reverse(*at), target.clone()));
    for (at, target) in all.into_iter().take(MAX_ENTRIES) {
        add(removed, target, at);
    }
}
