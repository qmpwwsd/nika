//! The usage refresh over the real index and project list, a fake of the transcripts and ledgers
//! kept in memory: what is read and counted. What is kept from one refresh to the next, the
//! bounds, the thread, the log and the real adapter have files of their own.

use std::sync::Arc;

use nika_kernel::ids::{
    AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId, SubagentId,
};
use nika_kernel::view::GroupKey;
use serde_json::json;

use super::app::usage::{FILE_AGE, Refreshed, UsageService, UsageState};
use super::domain::ledger::{Entry, Ledger, Tokens, UsageKey};
use super::infra::fake::{FakeLedgers, FakeUsage};
use crate::features::index::{
    FakeGeneral, FakeGit, FakeSource, Index, IndexPorts, NoGeneral, seen,
};
use crate::features::projects::{OsFolders, Projects, ProjectsSection};
use crate::features::sessions::{AgentRecord, AgentRole, AgentState, Sessions};
use crate::features::settings::{SettingsSection, SettingsService};
use crate::shared::clock::{Clock, FakeClock};
use crate::shared::config_fixture::ConfigDir;
use crate::shared::demo_project;

#[cfg(feature = "test-fakes")]
mod adapter;
mod bounds;
mod idle;
mod kept;
mod logged;
mod models;
mod moved;
mod summary;
mod thread;

const S1: &str = "11111111-1111-4111-8111-111111111111";
const S2: &str = "22222222-2222-4222-8222-222222222222";
const S3: &str = "33333333-3333-4333-8333-333333333333";
const S4: &str = "44444444-4444-4444-8444-444444444444";
const S5: &str = "55555555-5555-4555-8555-555555555555";
/// A folder no project lists.
const OUTSIDE: &str = if cfg!(windows) {
    r"C:\elsewhere"
} else {
    "/elsewhere"
};
const HOUR_MS: u64 = 3_600_000;

struct Rig {
    config: ConfigDir,
    sessions: Arc<Sessions>,
    clock: Arc<FakeClock>,
    source: Arc<FakeSource>,
    files: Arc<FakeUsage>,
    ledgers: Arc<FakeLedgers>,
    service: Arc<UsageService>,
}

fn demo() -> GroupKey {
    GroupKey::Project(demo_project::key())
}

fn other_dir() -> (String, ProjectKey) {
    demo_project::sibling("other")
}

fn other() -> GroupKey {
    GroupKey::Project(other_dir().1)
}

/// The config that lists the demo project and, when `both`, the folder beside it.
fn listing(config: &ConfigDir, both: bool) {
    let (dir, key) = other_dir();
    let mut projects = vec![json!({
        "key": demo_project::key(), "dir": demo_project::DIR, "name": "demo",
    })];
    if both {
        projects.push(json!({"key": key, "dir": dir, "name": "other"}));
    }
    let doc = json!({"version": 2, "projects": projects, "perProject": {}});
    config.write_config(doc.to_string().as_bytes());
}

fn rig() -> Rig {
    rig_with(&[S3])
}

/// Two listed projects, and `general` as nika's records of General sessions.
fn rig_with(general: &[&str]) -> Rig {
    let config = ConfigDir::new();
    listing(&config, true);
    let clock = Arc::new(FakeClock::new());
    let store = Arc::new(config.store(
        vec![Arc::new(SettingsSection), Arc::new(ProjectsSection)],
        clock.clone(),
    ));
    let source = Arc::new(FakeSource::default());
    {
        let mut sources = source.sources.lock().unwrap();
        sources.sessions_readable = true;
        sources.transcripts_readable = true;
    }
    let projects = Arc::new(Projects::new(
        store.clone(),
        Arc::new(OsFolders),
        clock.clone(),
        None,
    ));
    let records: Vec<_> = general.iter().map(|id| session(id)).collect();
    let sessions = Arc::new(Sessions::new());
    let index = Arc::new(Index::new(IndexPorts {
        source: source.clone(),
        sessions: sessions.clone(),
        projects: projects.clone(),
        settings: Arc::new(SettingsService::new(store)),
        general: if records.is_empty() {
            Arc::new(NoGeneral)
        } else {
            Arc::new(FakeGeneral(records))
        },
        git: Arc::new(FakeGit::default()),
        clock: clock.clone(),
        home: None,
        temp_root: None,
    }));
    let files = Arc::new(FakeUsage::default());
    let ledgers = Arc::new(FakeLedgers::default());
    let service = Arc::new(UsageService::new(
        index,
        projects,
        files.clone(),
        ledgers.clone(),
        clock.clone(),
    ));
    Rig {
        config,
        sessions,
        clock,
        source,
        files,
        ledgers,
        service,
    }
}

fn session(id: &str) -> SessionId {
    SessionId::parse(id).unwrap()
}

fn key(id: &str) -> UsageKey {
    UsageKey {
        session: session(id),
        agent: None,
    }
}

fn sub(id: &str, agent: &str) -> UsageKey {
    UsageKey {
        session: session(id),
        agent: Some(SubagentId::parse(agent).unwrap()),
    }
}

impl Rig {
    fn now(&self) -> u64 {
        self.clock.unix_ms()
    }

    fn hour(&self) -> u64 {
        self.now() / HOUR_MS
    }

    /// The index lists the session `id`, which ran in `cwd`.
    fn session(&self, id: &str, cwd: &str) {
        let mut one = seen(id);
        one.mtime_ms = self.now();
        one.facts.cwd = Some(cwd.to_owned());
        self.source.transcripts.lock().unwrap().push(one);
    }

    fn entry(&self, input: u64) -> Entry {
        Entry {
            hour: self.hour(),
            model: ModelId::parse("claude-opus-5-6").unwrap(),
            tokens: Tokens {
                input,
                ..Tokens::default()
            },
        }
    }

    /// An agent of the demo project that runs the session `id`.
    fn owned(&self, id: &str) {
        self.sessions
            .insert(AgentRecord {
                id: AgentId::from_bytes([1; 8]),
                project: demo_project::key(),
                name: AgentName::parse("demo").unwrap(),
                model: ModelId::parse("claude-haiku-5-5").unwrap(),
                role: AgentRole::Agent,
                session: session(id),
                process: None,
                agent_token: AgentToken::from_bytes([1; 32]),
                hook_token: HookToken::from_bytes([1; 32]),
                state: AgentState::started(self.now()),
            })
            .unwrap();
    }

    /// A transcript of one line of 10 bytes for each number, changed `ago` ms ago.
    fn file(&self, key: UsageKey, ago: u64, inputs: &[u64]) {
        let lines = inputs
            .iter()
            .map(|&input| (10, Some(self.entry(input))))
            .collect();
        self.files.put(key, self.now() - ago, lines);
    }

    fn refresh(&self) -> Refreshed {
        self.service.refresh()
    }

    /// The keys of the transcripts that were opened since the last call.
    fn opened(&self) -> Vec<UsageKey> {
        self.files.scans().into_iter().map(|scan| scan.0).collect()
    }

    /// Where the scans since the last call started.
    fn offsets(&self) -> Vec<u64> {
        self.files.scans().into_iter().map(|scan| scan.1).collect()
    }

    fn ledger(&self, group: &GroupKey) -> Ledger {
        let state: UsageState = self.service.state();
        let found = state.groups.iter().find(|(key, _, _)| key == group);
        found.map_or_else(Ledger::default, |(_, _, ledger)| Ledger::clone(ledger))
    }

    /// The input tokens of the transcript `key` in `group`.
    fn total(&self, group: &GroupKey, key: &UsageKey) -> u64 {
        let ledger = self.ledger(group);
        let file = ledger.files.get(key);
        file.map_or(0, |file| file.hours.values().map(|t| t.input).sum())
    }
}

#[test]
fn pos_projects_and_their_subagents_are_counted() {
    let rig = rig();
    // S1 is nika's own, and ran in another folder; S2 was started outside nika.
    rig.owned(S1);
    rig.session(S1, OUTSIDE);
    rig.session(S2, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.file(sub(S1, "a1"), 0, &[2]);
    rig.file(key(S2), 0, &[4]);
    assert_eq!(rig.service.state().as_of, None);

    let done = rig.refresh();

    assert_eq!(
        done,
        Refreshed {
            files: 3,
            bytes: 30,
            complete: true
        }
    );
    let kept = rig.ledgers.kept(&demo()).unwrap();
    assert_eq!(kept.files.len(), 3);
    assert_eq!(rig.total(&demo(), &sub(S1, "a1")), 2);
    let state = rig.service.state();
    assert_eq!((state.as_of, state.complete), (Some(rig.now()), true));
    let names: Vec<_> = state
        .groups
        .iter()
        .map(|g| (g.0.clone(), g.1.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            (demo(), "demo"),
            (other(), "other"),
            (GroupKey::General, "general")
        ]
    );
}

#[test]
fn pos_an_unchanged_file_is_not_opened_again() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 5, &[1]);
    rig.refresh();
    rig.opened();
    let saves = rig.ledgers.saves();

    assert_eq!(rig.refresh().files, 0);
    assert_eq!(rig.opened(), []);
    assert_eq!(
        rig.ledgers.saves(),
        saves,
        "an unchanged ledger is not saved"
    );

    rig.file(key(S1), 0, &[1, 2]);
    let done = rig.refresh();

    assert_eq!((done.files, done.bytes), (1, 10), "only the new bytes");
    assert_eq!(rig.offsets(), [10]);
    assert_eq!(rig.total(&demo(), &key(S1)), 3);
}

#[test]
fn neg_a_rewritten_file_counts_nothing_twice() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 5, &[1, 2]);
    rig.refresh();
    rig.opened();

    rig.file(key(S1), 0, &[8]);
    rig.refresh();

    assert_eq!(rig.offsets(), [0]);
    assert_eq!(rig.total(&demo(), &key(S1)), 8);
}

#[test]
fn neg_files_older_than_30_days_and_other_folders_are_never_opened() {
    let rig = rig();
    let age = u64::try_from(FILE_AGE.as_millis()).unwrap();
    rig.session(S1, demo_project::DIR);
    rig.session(S2, demo_project::DIR);
    rig.session(S4, OUTSIDE);
    rig.file(key(S1), age + 1, &[1]);
    rig.file(key(S2), age, &[1]);
    rig.file(key(S4), 0, &[1]);

    rig.refresh();

    assert_eq!(rig.opened(), [key(S2)]);
}

#[test]
fn pos_files_are_read_newest_first_over_all_groups() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.session(S2, &other_dir().0);
    rig.session(S3, OUTSIDE);
    rig.file(key(S1), 10, &[1]);
    rig.file(key(S3), 20, &[1]);
    rig.file(key(S2), 30, &[1]);

    rig.refresh();

    assert_eq!(rig.opened(), [key(S1), key(S3), key(S2)]);
}

#[test]
fn pos_general_sessions_have_their_own_ledger() {
    let with = rig();
    with.session(S3, OUTSIDE);
    with.file(key(S3), 0, &[7]);
    with.refresh();
    let general = with.ledgers.kept(&GroupKey::General).unwrap();
    assert_eq!(general.files.keys().collect::<Vec<_>>(), [&key(S3)]);
    assert_eq!(with.ledgers.kept(&demo()), None);

    let without = rig_with(&[]);
    without.session(S3, OUTSIDE);
    without.file(key(S3), 0, &[7]);
    assert_eq!(without.refresh().files, 0);
    assert_eq!(without.ledgers.kept(&GroupKey::General), None);
}

#[test]
fn neg_hours_far_ahead_are_not_taken_in() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    let at = |ahead| Entry {
        hour: rig.hour() + ahead,
        ..rig.entry(1)
    };
    let lines = vec![(10, Some(at(24))), (10, Some(at(25)))];
    rig.files.put(key(S1), rig.now(), lines);

    rig.refresh();

    let ledger = rig.ledger(&demo());
    let hours: Vec<_> = ledger.files[&key(S1)].hours.keys().map(|k| k.0).collect();
    assert_eq!(hours, [rig.hour() + 24]);
}
