//! The refresh over the real adapter, the real index and a synthetic Claude folder.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use nika_claude::testing::ClaudeFixture;
use nika_platform::user::current_owner;
use serde_json::{Value, json};

use super::{S1, demo, key, listing, sub};
use crate::features::index::{ClaudeSource, FakeGit, Index, IndexPorts, NoGeneral};
use crate::features::projects::{OsFolders, Projects, ProjectsSection};
use crate::features::read::app::usage::UsageService;
use crate::features::read::domain::ledger::{Ledger, UsageKey};
use crate::features::read::domain::{UsageFile, UsageFiles};
use crate::features::read::infra::fake::FakeLedgers;
use crate::features::read::infra::usage::ClaudeUsage;
use crate::features::sessions::Sessions;
use crate::features::settings::{SettingsSection, SettingsService};
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::ConfigDir;
use crate::shared::demo_project;

const SLUG: &str = "-work-demo";

/// The line that makes the transcript a conversation of the demo project.
fn asked() -> Value {
    json!({
        "type": "user",
        "cwd": demo_project::DIR,
        "message": {"role": "user", "content": "hi"},
    })
}

/// An assistant line of the message `id`, `input` tokens at the fake clock's hour.
fn answered(id: &str, input: u64) -> Value {
    json!({
        "type": "assistant",
        "cwd": demo_project::DIR,
        "timestamp": "2023-11-14T22:13:20.000Z",
        "message": {
            "id": id,
            "model": "claude-opus-5-6",
            "role": "assistant",
            "content": [],
            "usage": {"input_tokens": input, "output_tokens": 1},
        },
    })
}

struct Rig {
    fixture: ClaudeFixture,
    _config: ConfigDir,
    service: Arc<UsageService>,
}

fn rig() -> Rig {
    let fixture = ClaudeFixture::new();
    let config = ConfigDir::new();
    listing(&config, false);
    let clock = Arc::new(FakeClock::new());
    let store = Arc::new(config.store(
        vec![Arc::new(SettingsSection), Arc::new(ProjectsSection)],
        clock.clone(),
    ));
    let projects = Arc::new(Projects::new(
        store.clone(),
        Arc::new(OsFolders),
        clock.clone(),
        None,
    ));
    let owner = current_owner().unwrap();
    let nika = Some(fixture.root().join("nika"));
    let source = ClaudeSource::new(fixture.dir(), owner, None, nika);
    let index = Arc::new(Index::new(IndexPorts {
        source: Arc::new(source),
        sessions: Arc::new(Sessions::new()),
        projects: projects.clone(),
        settings: Arc::new(SettingsService::new(store)),
        general: Arc::new(NoGeneral),
        git: Arc::new(FakeGit::default()),
        clock: clock.clone(),
        home: None,
        temp_root: None,
    }));
    let service = UsageService::new(
        index,
        projects,
        Arc::new(ClaudeUsage::new(current_owner().unwrap())),
        Arc::new(FakeLedgers::default()),
        clock,
    );
    Rig {
        fixture,
        _config: config,
        service: Arc::new(service),
    }
}

impl Rig {
    /// Writes the transcript, changed at the time of its lines.
    fn transcript(&self, lines: &[Value]) -> PathBuf {
        let path = self.fixture.transcript(SLUG, S1, lines);
        changed_at(&path, ANSWERED_HOUR);
        path
    }

    /// Writes the subagent `a1`, changed at the time of its lines.
    fn subagent(&self, lines: &[Value]) -> PathBuf {
        let meta = json!({"agentType": "Explore"});
        self.fixture.subagent(SLUG, S1, "a1", &meta, lines);
        let file = format!("projects/{SLUG}/{S1}/subagents/agent-a1.jsonl");
        let path = self.fixture.root().join(file);
        changed_at(&path, ANSWERED_HOUR);
        path
    }

    fn ledger(&self) -> Ledger {
        let state = self.service.state();
        let found = state.groups.iter().find(|group| group.0 == demo());
        Ledger::clone(&found.unwrap().2)
    }

    /// The input tokens of the transcript `key`.
    fn total(&self, key: &UsageKey) -> u64 {
        let file = self.ledger().files.remove(key);
        file.map_or(0, |file| file.hours.values().map(|t| t.input).sum())
    }
}

#[test]
fn pos_a_message_split_across_two_refreshes_counts_once() {
    let rig = rig();
    rig.transcript(&[asked(), answered("m1", 5)]);
    rig.service.refresh();

    rig.transcript(&[asked(), answered("m1", 5), answered("m1", 5)]);
    let done = rig.service.refresh();

    let appended = format!("{}\n", answered("m1", 5)).len() as u64;
    assert_eq!((done.files, done.bytes), (1, appended));
    assert_eq!(rig.total(&key(S1)), 5);
}

/// An assistant line of the message `id` by the model `model`.
fn answered_by(model: &str, id: &str, input: u64) -> Value {
    let mut line = answered(id, input);
    line["message"]["model"] = json!(model);
    line
}

/// One line of 1 input token for each of `count` models.
fn models(count: usize) -> Vec<Value> {
    let numbered = (0..count).map(|n| {
        let id = format!("claude-m{n:02}");
        answered_by(&id, &format!("m{n:02}"), 1)
    });
    [asked()].into_iter().chain(numbered).collect()
}

#[test]
fn neg_one_scan_gives_at_most_32_models_and_claude_other() {
    let rig = rig();
    let path = rig.transcript(&models(40));
    let file = UsageFile {
        key: key(S1),
        size: fs::metadata(&path).unwrap().len(),
        path,
        mtime_ms: ANSWERED_HOUR * 3_600_000,
    };

    let scanned = ClaudeUsage::new(current_owner().unwrap())
        .scan(&file, 0, None, u64::MAX)
        .unwrap();

    let named: BTreeSet<_> = scanned.entries.iter().map(|e| e.model.as_str()).collect();
    assert_eq!(named.len(), 33);
    assert!(named.contains("claude-other"));
    let input: u64 = scanned.entries.iter().map(|e| e.tokens.input).sum();
    assert_eq!(input, 40);
}

#[test]
fn neg_a_split_message_of_a_model_over_the_limit_counts_once() {
    let rig = rig();
    let mut lines = models(32);
    lines.push(answered_by("claude-m32", "mx", 5));
    rig.transcript(&lines);
    rig.service.refresh();

    lines.push(answered_by("claude-m32", "mx", 5));
    rig.transcript(&lines);
    let done = rig.service.refresh();

    let appended = format!("{}\n", lines[lines.len() - 1]).len() as u64;
    assert_eq!((done.files, done.bytes), (1, appended));
    assert_eq!(rig.total(&key(S1)), 37);
    let file = rig.ledger().files.remove(&key(S1)).unwrap();
    let other: u64 = (file.hours.iter())
        .filter(|(at, _)| at.1.as_str() == "claude-other")
        .map(|(_, tokens)| tokens.input)
        .sum();
    assert_eq!(other, 5);
}

#[test]
fn pos_a_file_that_shrank_is_counted_anew() {
    let rig = rig();
    rig.transcript(&[asked(), answered("m1", 5), answered("m2", 6)]);
    rig.service.refresh();
    assert_eq!(rig.total(&key(S1)), 11);

    rig.transcript(&[asked(), answered("m3", 2)]);
    rig.service.refresh();

    assert_eq!(rig.total(&key(S1)), 2);
}

#[test]
fn pos_an_appended_line_and_a_subagent_are_counted() {
    let rig = rig();
    let first = [asked(), answered("m1", 5), answered("m2", 5)];
    rig.transcript(&first);
    rig.subagent(&[answered("s1", 3), answered("s2", 4)]);
    let done = rig.service.refresh();
    assert_eq!((done.files, done.complete), (2, true));
    assert_eq!(rig.total(&sub(S1, "a1")), 7);

    let mut grown = first.to_vec();
    grown.push(answered("m3", 8));
    rig.transcript(&grown);
    let again = rig.service.refresh();

    let appended = format!("{}\n", grown[3]).len() as u64;
    assert_eq!((again.files, again.bytes), (1, appended));
    assert_eq!(rig.total(&key(S1)), 18);
}

/// The hour of every line of [`answered`].
const ANSWERED_HOUR: u64 = 1_700_000_000_000 / 3_600_000;

/// Sets the time of the file at `path` to the start of the hour `hour`.
fn changed_at(path: &Path, hour: u64) {
    let file = fs::File::options().write(true).open(path).unwrap();
    let at = UNIX_EPOCH + Duration::from_secs(hour * 3_600);
    file.set_modified(at).unwrap();
}

/// The input tokens that one scan of `lines` gives for a file changed at the hour `changed`.
fn scanned_input(changed: u64) -> u64 {
    let rig = rig();
    let path = rig.transcript(&[asked(), answered("m1", 5)]);
    let file = UsageFile {
        key: key(S1),
        size: fs::metadata(&path).unwrap().len(),
        path,
        mtime_ms: changed * 3_600_000,
    };
    let scanned = ClaudeUsage::new(current_owner().unwrap())
        .scan(&file, 0, None, u64::MAX)
        .unwrap();
    scanned.entries.iter().map(|e| e.tokens.input).sum()
}

#[test]
fn neg_a_transcript_of_old_hours_gives_no_entries() {
    assert_eq!(scanned_input(ANSWERED_HOUR + 720), 5);
    assert_eq!(scanned_input(ANSWERED_HOUR + 721), 0);
}

#[test]
fn neg_a_scan_gives_no_hour_far_after_the_files_mtime() {
    assert_eq!(scanned_input(ANSWERED_HOUR - 24), 5);
    assert_eq!(scanned_input(ANSWERED_HOUR - 25), 0);
}

#[test]
fn pos_no_transcript_folder_is_complete() {
    let done = rig().service.refresh();

    assert_eq!((done.files, done.complete), (0, true));
}

/// Whether a refresh is complete with a transcript changed at the hour `changed` that cannot
/// be opened, because it has a second hard link.
fn complete_with_a_refused_transcript(changed: u64) -> bool {
    let rig = rig();
    let path = rig.transcript(&[asked(), answered("m1", 5)]);
    changed_at(&path, changed);
    fs::hard_link(&path, rig.fixture.root().join("second")).unwrap();

    let done = rig.service.refresh();

    assert_eq!(done.files, 0);
    done.complete
}

#[test]
fn neg_a_recent_transcript_that_cannot_be_opened_is_not_complete() {
    assert!(!complete_with_a_refused_transcript(ANSWERED_HOUR));
    // A file with no time may be a new one.
    assert!(!complete_with_a_refused_transcript(0));
}

#[test]
fn pos_an_old_transcript_that_cannot_be_opened_leaves_it_complete() {
    assert!(complete_with_a_refused_transcript(ANSWERED_HOUR - 721));
}

/// Whether a refresh is complete while the folder `folder` of the Claude folder has `mode`.
#[cfg(unix)]
fn complete_with_mode(folder: &str, mode: u32) -> bool {
    use std::os::unix::fs::PermissionsExt;

    let rig = rig();
    rig.transcript(&[asked(), answered("m1", 5)]);
    rig.subagent(&[answered("s1", 3)]);
    let path = rig.fixture.root().join(folder);
    let set = |mode| fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    set(mode);

    let done = rig.service.refresh();

    set(0o700);
    done.complete
}

#[cfg(unix)]
#[test]
fn neg_a_transcript_folder_that_cannot_be_listed_is_not_complete() {
    assert!(!complete_with_mode(&format!("projects/{SLUG}"), 0o000));
    // The names are listed, and no file can be looked at.
    assert!(!complete_with_mode(&format!("projects/{SLUG}"), 0o600));
    assert!(!complete_with_mode("projects", 0o000));
    assert!(!complete_with_mode("projects", 0o600));
}

#[cfg(unix)]
#[test]
fn neg_a_subagent_folder_that_cannot_be_listed_is_not_complete() {
    let session = format!("projects/{SLUG}/{S1}");
    assert!(!complete_with_mode(&format!("{session}/subagents"), 0o000));
    assert!(!complete_with_mode(&format!("{session}/subagents"), 0o600));
    assert!(!complete_with_mode(&session, 0o000));
}

/// Every file below `dir`: its bytes and the time it was changed.
fn files_below(dir: &Path, found: &mut BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_below(&path, found);
        } else {
            let changed = fs::metadata(&path).unwrap().modified().unwrap();
            found.insert(path.clone(), (fs::read(&path).unwrap(), changed));
        }
    }
}

#[test]
fn neg_claudes_folder_is_not_written() {
    let rig = rig();
    rig.transcript(&[asked(), answered("m1", 5)]);
    rig.subagent(&[answered("s1", 3)]);
    let mut before = BTreeMap::new();
    files_below(rig.fixture.root(), &mut before);

    assert_eq!(rig.service.refresh().files, 2);

    let mut after = BTreeMap::new();
    files_below(rig.fixture.root(), &mut after);
    assert_eq!(after, before);
}
