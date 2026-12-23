//! The list of removed sessions and folders: its file form, its store on a real disk and its
//! service over a fake of the file port.
//!
//! Over 400 lines: the cases of one feature, which share their rig.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};
use nika_platform::paths::Paths;
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::json;

use super::app::HiddenService;
use super::domain::HiddenFile;
use super::domain::store::{FILE_MAX, MAX_AGE_MS, MAX_ENTRIES, Target, encode, parse, prune};
use super::infra::fake::FakeHiddenFile;
use super::infra::file::HiddenStore;
use crate::features::index::{FakeGit, FakeSource, Index, IndexPorts, NoGeneral, Removed};
use crate::features::projects::{OsFolders, Projects, ProjectsSection};
use crate::features::sessions::{AgentEvent, AgentRecord, AgentRole, AgentState, Sessions};
use crate::features::settings::{SettingsSection, SettingsService};
use crate::shared::clock::{Clock, FakeClock};
use crate::shared::config_fixture::ConfigDir;
use crate::shared::log::HostLog;

const S1: &str = "11111111-1111-4111-8111-111111111111";
const S2: &str = "22222222-2222-4222-8222-222222222222";
const KA: &str = "1111111111111111";
const DAY_MS: u64 = 86_400_000;
const NOW: u64 = 1_800_000_000_000;

fn session(text: &str) -> SessionId {
    SessionId::parse(text).unwrap()
}

fn key(text: &str) -> ProjectKey {
    ProjectKey::parse(text).unwrap()
}

/// A session id that differs for each `n`.
fn numbered(n: u32) -> SessionId {
    session(&format!("{n:08x}-1111-4111-8111-111111111111"))
}

fn numbered_key(n: u32) -> ProjectKey {
    key(&format!("{n:016x}"))
}

/// The service over `file`, a fresh index and agent table, and the clock.
struct Rig {
    _config: ConfigDir,
    clock: Arc<FakeClock>,
    source: Arc<FakeSource>,
    sessions: Arc<Sessions>,
    index: Arc<Index>,
    hidden: Arc<HiddenService>,
}

fn rig_over(file: Arc<dyn HiddenFile>, log: Option<Arc<HostLog>>) -> Rig {
    let config = ConfigDir::new();
    let clock = Arc::new(FakeClock::new());
    let store = Arc::new(config.store(
        vec![Arc::new(SettingsSection), Arc::new(ProjectsSection)],
        clock.clone(),
    ));
    let source = Arc::new(FakeSource::default());
    let sessions = Arc::new(Sessions::new());
    let projects = Arc::new(Projects::new(
        store.clone(),
        Arc::new(OsFolders),
        clock.clone(),
        None,
    ));
    let index = Arc::new(Index::new(IndexPorts {
        source: source.clone(),
        sessions: sessions.clone(),
        projects: projects.clone(),
        settings: Arc::new(SettingsService::new(store)),
        general: Arc::new(NoGeneral),
        git: Arc::new(FakeGit::default()),
        clock: clock.clone(),
        home: None,
        temp_root: None,
    }));
    let service = HiddenService::new(file, index.clone(), projects, clock.clone());
    let service = match log {
        Some(log) => service.warning_to(log),
        None => service,
    };
    Rig {
        _config: config,
        clock,
        source,
        sessions,
        index,
        hidden: Arc::new(service),
    }
}

fn rig() -> (Rig, Arc<FakeHiddenFile>) {
    let file = Arc::new(FakeHiddenFile::default());
    (rig_over(file.clone(), None), file)
}

impl Rig {
    fn now(&self) -> u64 {
        self.clock.unix_ms()
    }

    fn agent(&self, number: u8, session_id: &str) -> AgentId {
        let agent = AgentId::from_bytes([number; 8]);
        self.sessions
            .insert(AgentRecord {
                id: agent.clone(),
                project: key(KA),
                name: AgentName::parse(&format!("agent-{number}")).unwrap(),
                model: ModelId::parse("claude-haiku-5-5").unwrap(),
                role: AgentRole::Agent,
                session: session(session_id),
                process: None,
                agent_token: AgentToken::from_bytes([number; 32]),
                hook_token: HookToken::from_bytes([number; 32]),
                state: AgentState::started(self.now()),
            })
            .unwrap();
        agent
    }
}

/// The ids and keys of `removed`, as text.
fn listed(removed: &Removed) -> (Vec<String>, Vec<String>) {
    let sessions = removed.sessions.keys().map(|s| s.as_str().to_owned());
    let groups = removed.groups.keys().map(|k| k.as_str().to_owned());
    (sessions.collect(), groups.collect())
}

fn text(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|&part| part.to_owned()).collect()
}

#[test]
fn pos_a_removal_shows_in_the_next_snapshot() {
    let (rig, _file) = rig();
    let ended = rig.agent(1, S1);
    rig.sessions
        .apply(
            &ended,
            AgentEvent::Exited { code: Some(0) },
            None,
            rig.now(),
        )
        .unwrap();
    let before = rig.index.snapshot(&rig.hidden.removed());
    assert_eq!(before.hidden, 0);

    rig.hidden.remove(Target::Session(session(S1))).unwrap();
    let after = rig.index.snapshot(&rig.hidden.removed());

    assert_eq!(after.hidden, 1);
    assert_eq!(rig.source.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn pos_the_store_round_trips_and_is_private() {
    let temp = TempDir::new().unwrap();
    let paths = Paths {
        config: temp.path().join("config"),
        state: temp.path().join("state"),
        run: temp.path().join("state").join("run"),
    };
    let owner = current_owner().unwrap();
    let store = HiddenStore::new(&paths, owner);
    assert_eq!(store.load(), Ok(None));
    assert!(!paths.state.exists(), "a read makes nothing");
    let removed = Removed {
        sessions: BTreeMap::from([(session(S1), 5)]),
        groups: BTreeMap::from([(key(KA), 7)]),
    };

    store.save(&encode(&removed)).unwrap();

    let bytes = store.load().unwrap().unwrap();
    let expected = format!(
        "{{\"v\":1,\"sessions\":{{\"{S1}\":{{\"at\":5}}}},\"groups\":{{\"{KA}\":{{\"at\":7}}}}}}\n"
    );
    assert_eq!(String::from_utf8(bytes.clone()).unwrap(), expected);
    assert_eq!(parse(&bytes, NOW).0, removed);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&paths.hidden_file()), 0o600);
        assert_eq!(mode(&paths.state), 0o700);
    }
}

#[test]
fn pos_expiry_and_caps() {
    let mut removed = Removed {
        sessions: BTreeMap::from([
            (session(S1), NOW - MAX_AGE_MS),
            (session(S2), NOW - MAX_AGE_MS - 1),
        ]),
        groups: BTreeMap::new(),
    };
    assert_eq!(prune(&mut removed, &BTreeSet::new(), NOW, None), 1);
    assert_eq!(listed(&removed).0, text(&[S1]));

    // 501 entries over both kinds: the oldest goes.
    let mut full = Removed::default();
    for n in 0..300 {
        full.sessions
            .insert(numbered(n), NOW - 1_000 + u64::from(n));
    }
    for n in 0..201 {
        full.groups
            .insert(numbered_key(n), NOW - 500 + u64::from(n));
    }
    assert_eq!(prune(&mut full, &BTreeSet::new(), NOW, None), 1);
    assert_eq!(full.sessions.len() + full.groups.len(), MAX_ENTRIES);
    assert!(!full.sessions.contains_key(&numbered(0)));
    assert!(full.sessions.contains_key(&numbered(1)));

    // The longest entries, all of them sessions, fit the read limit.
    let mut longest = Removed::default();
    for n in 0..500 {
        longest.sessions.insert(numbered(n), u64::MAX);
    }
    let size = encode(&longest).len();
    assert!(size < usize::try_from(FILE_MAX).unwrap(), "{size}");
}

/// What a real store over `state` says of `contents`, `None` for no file.
fn hides(contents: Option<&[u8]>, link: Option<bool>) -> (Removed, bool) {
    let temp = TempDir::new().unwrap();
    let paths = Paths {
        config: temp.path().join("config"),
        state: temp.path().join("state"),
        run: temp.path().join("run"),
    };
    fs::create_dir(&paths.state).unwrap();
    let file = paths.hidden_file();
    let target = temp.path().join("target.json");
    match (contents, link) {
        (Some(bytes), None) => fs::write(&file, bytes).unwrap(),
        (Some(bytes), Some(symbolic)) => {
            fs::write(&target, bytes).unwrap();
            if symbolic {
                #[cfg(unix)]
                std::os::unix::fs::symlink(&target, &file).unwrap();
            } else {
                fs::hard_link(&target, &file).unwrap();
            }
        }
        (None, _) => {}
    }
    let store = HiddenStore::new(&paths, current_owner().unwrap());
    let loaded = store.load().unwrap();
    let (removed, warned) = loaded.map_or((Removed::default(), None), |b| parse(&b, NOW));
    assert_eq!(file.exists(), contents.is_some(), "a read makes nothing");
    (removed, warned.is_some())
}

#[test]
fn neg_bad_files_hide_nothing() {
    let good = format!("{{\"v\":1,\"sessions\":{{\"{S1}\":{{\"at\":1}}}},\"groups\":{{}}}}");
    let big = format!("{good}{}", " ".repeat(65_537 - good.len()));
    let bad: [&[u8]; 5] = [
        b"{",
        br#"{"v":2,"sessions":{},"groups":{}}"#,
        b"[]",
        br#"{"v":1,"sessions":[],"groups":{}}"#,
        big.as_bytes(),
    ];
    for bytes in bad {
        assert_eq!(
            hides(Some(bytes), None),
            (Removed::default(), true),
            "{}",
            bytes.len()
        );
    }
    assert_eq!(
        hides(Some(good.as_bytes()), Some(false)),
        (Removed::default(), true)
    );
    #[cfg(unix)]
    assert_eq!(
        hides(Some(good.as_bytes()), Some(true)),
        (Removed::default(), true)
    );
    assert_eq!(hides(None, None), (Removed::default(), false));
    // The control: the good file does hide.
    assert_eq!(hides(Some(good.as_bytes()), None).0.sessions.len(), 1);
}

#[test]
fn neg_bad_entries_are_left_out() {
    let at = |value: serde_json::Value| {
        let doc = json!({"v": 1, "sessions": {S1: {"at": value}}, "groups": {}});
        parse(doc.to_string().as_bytes(), NOW)
    };
    for bad in [json!(-1), json!(1.5), json!("1"), json!(NOW + DAY_MS + 1)] {
        assert_eq!(
            at(bad.clone()),
            (Removed::default(), Some("entries-ignored")),
            "{bad}"
        );
    }
    assert_eq!(at(json!(NOW + DAY_MS)).1, None);
    let doc = json!({
        "v": 1,
        "sessions": {"bad": {"at": 1}, S2: 7, S1: {"at": 1, "name": "extra"}},
        "groups": {"nope": {"at": 1}, KA: {"at": 2}},
    });
    let (removed, warning) = parse(doc.to_string().as_bytes(), NOW);
    assert_eq!(listed(&removed), (text(&[S1]), text(&[KA])));
    assert_eq!(warning, Some("entries-ignored"));
}

#[test]
fn pos_writes_from_many_threads_keep_every_entry() {
    let (rig, file) = rig();
    file.fail_next.store(true, Ordering::SeqCst);
    assert!(rig.hidden.remove(Target::Session(numbered(99))).is_err());

    std::thread::scope(|scope| {
        for n in 0..20 {
            let hidden = &rig.hidden;
            scope.spawn(move || hidden.remove(Target::Session(numbered(n))).unwrap());
        }
    });

    let removed = rig.hidden.removed();
    assert_eq!(removed.sessions.len(), 20);
}

#[test]
fn neg_two_writes_at_once_lose_no_entry() {
    let (rig, file) = rig();
    file.meet.store(true, Ordering::SeqCst);

    std::thread::scope(|scope| {
        for n in 0..2 {
            let hidden = &rig.hidden;
            scope.spawn(move || hidden.remove(Target::Session(numbered(n))).unwrap());
        }
    });

    assert_eq!(rig.hidden.removed().sessions.len(), 2);
}

#[test]
fn neg_the_entry_just_added_is_never_the_one_the_cap_drops() {
    let (rig, file) = rig();
    let ahead = rig.now() + DAY_MS;
    let mut full = Removed::default();
    for n in 0..500 {
        full.sessions.insert(numbered(n), ahead);
    }
    file.save(&encode(&full)).unwrap();

    assert_eq!(rig.hidden.remove(Target::Session(session(S1))), Ok(1));

    let kept = rig.hidden.removed();
    assert_eq!(kept.sessions.len(), MAX_ENTRIES);
    assert!(kept.sessions.contains_key(&session(S1)));
}

#[test]
fn pos_every_write_drops_live_agents_and_expired_entries() {
    let (rig, file) = rig();
    let now = rig.now();
    let old = Removed {
        sessions: BTreeMap::from([(session(S1), now - 10), (numbered(1), now - MAX_AGE_MS - 1)]),
        groups: BTreeMap::from([(key(KA), now - 10)]),
    };
    file.save(&encode(&old)).unwrap();
    let _live = rig.agent(1, S1);
    let ended = rig.agent(2, S2);
    rig.sessions
        .apply(
            &ended,
            AgentEvent::Exited { code: Some(0) },
            None,
            rig.now(),
        )
        .unwrap();

    // The live agent's and the expired entry go; the ended agent's stays; folders stay.
    assert_eq!(rig.hidden.remove(Target::Session(session(S2))), Ok(2));

    let kept = parse(&file.load().unwrap().unwrap(), now).0;
    assert_eq!(listed(&kept), (text(&[S2]), text(&[KA])));
}

#[test]
fn pos_an_unhide_takes_one_entry_and_a_missing_one_writes_nothing() {
    let (rig, file) = rig();
    rig.hidden.remove(Target::Group(key(KA))).unwrap();
    let writes = file.writes.load(Ordering::SeqCst);

    rig.hidden.show(&Target::Session(session(S1))).unwrap();
    assert_eq!(file.writes.load(Ordering::SeqCst), writes);
    rig.hidden.show(&Target::Group(key(KA))).unwrap();

    assert_eq!(rig.hidden.removed(), Removed::default());
}

/// The lines of the log of `paths` that say the list was ignored.
fn ignored_lines(paths: &Paths) -> Vec<String> {
    let text = fs::read_to_string(paths.state.join("logs").join("host.log")).unwrap_or_default();
    text.lines()
        .filter(|line| line.contains("hidden_ignored"))
        .map(|line| {
            line.split_once(' ')
                .map_or(line, |(_, rest)| rest)
                .to_owned()
        })
        .collect()
}

#[test]
fn neg_a_list_that_cannot_be_read_hides_nothing_and_says_so() {
    let temp = TempDir::new().unwrap();
    let paths = Paths {
        config: temp.path().join("config"),
        state: temp.path().join("state"),
        run: temp.path().join("run"),
    };
    let log = Arc::new(HostLog::open(&paths).unwrap());
    let file = Arc::new(FakeHiddenFile::default());
    let rig = rig_over(file.clone(), Some(log));
    rig.hidden.remove(Target::Group(key(KA))).unwrap();

    file.fail_load.store(true, Ordering::SeqCst);
    assert_eq!(rig.hidden.removed(), Removed::default());
    file.fail_load.store(true, Ordering::SeqCst);
    assert_eq!(rig.hidden.list().groups.len(), 0);

    assert_eq!(ignored_lines(&paths), ["hidden_ignored why=cannot-read"]);
    assert_eq!(rig.hidden.removed().groups.len(), 1, "the entry is there");
}

#[test]
fn neg_one_warning_for_each_distinct_cause() {
    let temp = TempDir::new().unwrap();
    let paths = Paths {
        config: temp.path().join("config"),
        state: temp.path().join("state"),
        run: temp.path().join("run"),
    };
    let log = Arc::new(HostLog::open(&paths).unwrap());
    let file = Arc::new(FakeHiddenFile::default());
    let rig = rig_over(file.clone(), Some(log));

    for bytes in [&b"{"[..], b"{", br#"{"v":2}"#, b"{"] {
        file.save(bytes).unwrap();
        rig.clock.advance(Duration::from_secs(1));
        assert_eq!(rig.hidden.removed(), Removed::default());
    }

    assert_eq!(
        ignored_lines(&paths),
        ["hidden_ignored why=unreadable", "hidden_ignored why=shape"]
    );
}
