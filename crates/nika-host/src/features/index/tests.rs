//! The index over a fake of Claude's files, the real agent table, a real project list and
//! settings, and a disk that is only in memory.
//!
//! Over 400 lines: the cases of one service, which share their rig.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use nika_kernel::frame::MAX_FRAME_BYTES;
use nika_kernel::ids::{
    AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId, SubagentId,
};
use nika_kernel::proto::{Event, Topic};
use nika_kernel::view::{
    GroupKey, GroupKind, RowState, SessionRow, Snapshot, SubagentRow, SubagentState,
};
use serde_json::json;

use super::app::{Found, Index, IndexPorts, IndexUnreadable, Running, SNAPSHOT_MAX, SOURCE_TTL};
use super::domain::facts::builders::{S1, S2, S3, id, live, seen};
use super::domain::facts::{Live, Reported, Seen, SeenContext, Sub};
use super::domain::folders::CWD_MAX;
use super::domain::folders::{GitEntry, slug};
use super::domain::removed::Removed;
use super::domain::sources::{GeneralRecords, SessionSource, Sources, TranscriptRef};
use super::infra::fake::{FakeGeneral, FakeGit, FakeSource};
use super::infra::general::{NoGeneral, NoSource};
use crate::features::projects::{OsFolders, Projects, ProjectsSection};
use crate::features::sessions::{AgentEvent, AgentRecord, AgentRole, AgentState, Sessions};
use crate::features::settings::{SettingsSection, SettingsService};
use crate::shared::clock::{Clock, FakeClock};
use crate::shared::config_fixture::ConfigDir;
use crate::shared::demo_project;
#[cfg(feature = "test-fakes")]
use {
    super::infra::claude::ClaudeSource, nika_claude::testing::ClaudeFixture,
    nika_platform::user::current_owner,
};

const S4: &str = "44444444-4444-4444-8444-444444444444";
const DAY_MS: u64 = 86_400_000;

/// The index over a project list that holds the demo project.
struct Rig {
    _config: ConfigDir,
    clock: Arc<FakeClock>,
    source: Arc<FakeSource>,
    sessions: Arc<Sessions>,
    index: Index,
}

/// What a test sets up before the index is built.
#[derive(Default)]
struct Setup {
    git: Arc<FakeGit>,
    general: Option<Vec<SessionId>>,
    temp_root: Option<PathBuf>,
    /// A source the index reads instead of the rig's fake, which then stays unused.
    source: Option<Arc<dyn SessionSource>>,
}

impl Setup {
    fn build(self) -> Rig {
        let config = ConfigDir::new();
        let doc = json!({
            "version": 2,
            "projects": [{"key": demo_project::key(), "dir": demo_project::DIR, "name": "demo"}],
            "perProject": {},
        });
        config.write_config(doc.to_string().as_bytes());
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
        let sessions = Arc::new(Sessions::new());
        let general: Arc<dyn GeneralRecords> = match self.general {
            Some(ids) => Arc::new(FakeGeneral(ids)),
            None => Arc::new(NoGeneral),
        };
        let read: Arc<dyn SessionSource> = match self.source {
            Some(other) => other,
            None => source.clone(),
        };
        let index = Index::new(IndexPorts {
            source: read,
            sessions: sessions.clone(),
            projects: Arc::new(Projects::new(
                store.clone(),
                Arc::new(OsFolders),
                clock.clone(),
                None,
            )),
            settings: Arc::new(SettingsService::new(store)),
            general,
            git: self.git,
            clock: clock.clone(),
            home: None,
            temp_root: self.temp_root,
        });
        Rig {
            _config: config,
            clock,
            source,
            sessions,
            index,
        }
    }
}

impl Rig {
    fn now(&self) -> u64 {
        self.clock.unix_ms()
    }

    /// A transcript of `session` in `cwd`, written `age_ms` ago.
    fn transcript(&self, session: &str, cwd: &str, age_ms: u64) {
        let mut one: Seen = seen(session);
        one.mtime_ms = self.now() - age_ms;
        one.facts.cwd = Some(cwd.to_owned());
        self.source.transcripts.lock().unwrap().push(one);
    }

    fn entry(&self, entry: Live) {
        self.source.sources.lock().unwrap().live.push(entry);
    }

    /// A live registry entry of `session` in `cwd`, started `ago_ms` ago.
    fn running(&self, session: &str, cwd: &str, ago_ms: u64) {
        let mut entry = live(session);
        entry.cwd = Some(cwd.to_owned());
        entry.started_at = Some(self.now() - ago_ms);
        self.entry(entry);
    }

    /// An agent of the demo project that runs `session`; its number is its id.
    fn agent(&self, number: u8, session: &str) -> AgentId {
        let agent = AgentId::from_bytes([number; 8]);
        self.sessions
            .insert(AgentRecord {
                id: agent.clone(),
                project: demo_project::key(),
                name: AgentName::parse(&format!("agent-{number}")).unwrap(),
                model: ModelId::parse("claude-haiku-5-5").unwrap(),
                role: AgentRole::Agent,
                session: id(session),
                process: None,
                agent_token: AgentToken::from_bytes([number; 32]),
                hook_token: HookToken::from_bytes([number; 32]),
                state: AgentState::started(self.now()),
            })
            .unwrap();
        agent
    }

    fn end(&self, agent: &AgentId) {
        let ended = AgentEvent::Exited { code: Some(0) };
        self.sessions.apply(agent, ended, None, self.now()).unwrap();
    }

    fn row(&self, session: &str) -> SessionRow {
        rows(&self.index.snapshot(&Removed::default()))
            .into_iter()
            .find(|row| row.session == id(session))
            .unwrap()
    }

    fn of(&self, group: &GroupKey) -> Vec<SessionId> {
        let (files, _) = self.index.transcripts_of(group);
        files.into_iter().map(|file| file.session).collect()
    }

    fn reads(&self) -> u32 {
        self.source.reads.load(Ordering::SeqCst)
    }
}

fn rows(snapshot: &Snapshot) -> Vec<SessionRow> {
    let groups = snapshot.groups.iter();
    groups.flat_map(|group| group.sessions.clone()).collect()
}

fn demo() -> GroupKey {
    GroupKey::Project(demo_project::key())
}

fn other() -> (String, ProjectKey) {
    demo_project::sibling("other")
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the cases compare it with what find answers"
)]
fn row_of(live: bool, owned: bool, host: bool, group: GroupKey) -> Result<Found, IndexUnreadable> {
    Ok(Found::Row {
        live: if live { Running::Yes } else { Running::No },
        owned,
        host,
        group,
    })
}

/// The answer about an outside session of the demo project that nothing says runs or not.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the cases compare it with what find answers"
)]
fn unknown_row() -> Result<Found, IndexUnreadable> {
    Ok(Found::Row {
        live: Running::Unknown,
        owned: false,
        host: false,
        group: demo(),
    })
}

/// A rig with the running S1, the recent S2 and the old S3, which only its transcript gives.
fn three_sessions() -> Rig {
    let rig = Setup::default().build();
    rig.running(S1, demo_project::DIR, 10);
    rig.transcript(S2, demo_project::DIR, 1_000);
    rig.transcript(S3, demo_project::DIR, 60 * DAY_MS);
    rig
}

#[test]
fn pos_a_registry_read_in_full_says_what_does_not_run() {
    let rig = three_sessions();

    assert_eq!(rig.index.find(&id(S1)), row_of(true, false, false, demo()));
    assert_eq!(rig.index.find(&id(S2)), row_of(false, false, false, demo()));
    assert_eq!(rig.index.find(&id(S3)), row_of(false, false, false, demo()));
}

#[test]
fn neg_without_a_readable_registry_a_session_not_seen_running_is_unknown() {
    let rig = three_sessions();
    rig.source.sources.lock().unwrap().sessions_readable = false;

    assert_eq!(rig.index.find(&id(S1)), row_of(true, false, false, demo()));
    assert_eq!(rig.index.find(&id(S2)), unknown_row());
    assert_eq!(rig.index.find(&id(S3)), unknown_row());
}

#[test]
fn neg_with_a_skipped_registry_file_a_session_not_seen_running_is_unknown() {
    let rig = three_sessions();
    rig.source.sources.lock().unwrap().skipped = 1;

    assert_eq!(rig.index.find(&id(S1)), row_of(true, false, false, demo()));
    assert_eq!(rig.index.find(&id(S2)), unknown_row());
    assert_eq!(rig.index.find(&id(S3)), unknown_row());
}

#[cfg(feature = "test-fakes")]
#[test]
fn neg_a_registry_file_that_does_not_parse_makes_an_entryless_session_unknown() {
    let fixture = ClaudeFixture::new();
    let line = json!({
        "type": "user",
        "cwd": demo_project::DIR,
        "message": {"role": "user", "content": "hello"},
    });
    let _ = fixture.transcript("demo", S2, &[line]);
    // An empty `sessions` folder is a registry read in full.
    std::fs::create_dir_all(fixture.dir().sessions()).unwrap();
    let find = || {
        let owner = current_owner().unwrap();
        let source = ClaudeSource::new(fixture.dir(), owner, None, None);
        let setup = Setup {
            source: Some(Arc::new(source)),
            ..Setup::default()
        };
        setup.build().index.find(&id(S2))
    };
    assert_eq!(find(), row_of(false, false, false, demo()));

    fixture.raw("sessions/1.json", b"{");

    assert_eq!(find(), unknown_row());
}

#[test]
fn pos_a_snapshot_lists_owned_and_outside_sessions_by_group() {
    let rig = Setup::default().build();
    let (folder, folder_key) = other();
    rig.agent(1, S1);
    rig.running(S1, demo_project::DIR, 10);
    rig.transcript(S1, demo_project::DIR, 1_000);
    rig.transcript(S2, demo_project::DIR, 2_000);
    rig.transcript(S3, &folder, 3_000);
    rig.source.sources.lock().unwrap().skipped = 2;
    rig.source.sources.lock().unwrap().more = 5;

    let snapshot = rig.index.snapshot(&Removed::default());

    let shape: Vec<_> = snapshot
        .groups
        .iter()
        .map(|group| {
            let sessions: Vec<_> = group.sessions.iter().map(|r| r.session.clone()).collect();
            (group.kind, group.key.clone(), group.name.clone(), sessions)
        })
        .collect();
    assert_eq!(
        shape,
        [
            (
                GroupKind::Project,
                demo(),
                "demo".to_owned(),
                vec![id(S1), id(S2)]
            ),
            (
                GroupKind::Folder,
                GroupKey::Project(folder_key),
                "other".to_owned(),
                vec![id(S3)]
            ),
        ]
    );
    let owned: Vec<_> = rows(&snapshot).iter().map(|r| r.agent.is_some()).collect();
    assert_eq!(owned, [true, false, false]);
    assert_eq!(
        (snapshot.hidden, snapshot.skipped, snapshot.more),
        (0, 2, 5)
    );
    assert!(snapshot.sessions_readable && snapshot.transcripts_readable);
}

#[test]
fn pos_the_sources_are_read_once_in_three_seconds() {
    let rig = Setup::default().build();
    rig.index.snapshot(&Removed::default());
    rig.index.snapshot(&Removed::default());
    assert_eq!(rig.reads(), 1);
    rig.clock.advance(Duration::from_millis(2_999));
    rig.index.snapshot(&Removed::default());
    assert_eq!(rig.reads(), 1);
    rig.clock.advance(Duration::from_millis(1));
    rig.index.snapshot(&Removed::default());
    assert_eq!(rig.reads(), 2);
}

#[test]
fn neg_a_reader_that_panics_does_not_stop_the_index() {
    let rig = Setup::default().build();
    rig.source.panics.store(true, Ordering::SeqCst);
    let index = &rig.index;
    let panicked = std::thread::scope(|s| {
        s.spawn(|| index.snapshot(&Removed::default()))
            .join()
            .is_err()
    });
    assert!(panicked);
    rig.transcript(S1, demo_project::DIR, 0);

    assert_eq!(rows(&rig.index.snapshot(&Removed::default())).len(), 1);
    assert_eq!(rig.reads(), 2);
}

#[test]
fn neg_a_read_that_took_longer_than_the_ttl_is_not_stale_on_arrival() {
    let rig = Setup::default().build();
    *rig.source.slow.lock().unwrap() = Some((rig.clock.clone(), SOURCE_TTL));
    rig.index.snapshot(&Removed::default());
    rig.index.snapshot(&Removed::default());

    assert_eq!(rig.reads(), 1);
}

#[test]
fn pos_an_agent_that_ends_shows_at_once() {
    let rig = Setup::default().build();
    let agent = rig.agent(1, S1);
    // The registry entry of the process that ran the agent: it started before the end.
    rig.running(S1, demo_project::DIR, 1_000);
    assert_eq!(rig.row(S1).state, RowState::Working);

    rig.end(&agent);

    assert_eq!(rig.row(S1).state, RowState::Ended);
    assert_eq!(rig.index.find(&id(S1)), row_of(false, true, false, demo()));
    assert_eq!(rig.reads(), 1);
}

#[test]
fn pos_an_ended_agent_that_runs_again_is_live() {
    let rig = Setup::default().build();
    let agent = rig.agent(1, S1);
    rig.end(&agent);
    let mut entry = live(S1);
    entry.started_at = Some(rig.now() + 1);
    entry.cwd = Some(demo_project::DIR.to_owned());
    rig.entry(entry);

    assert_eq!(rig.index.find(&id(S1)), row_of(true, true, false, demo()));
}

#[test]
fn pos_a_session_that_still_runs_is_live_from_the_next_read_after_the_end() {
    let rig = Setup::default().build();
    let agent = rig.agent(1, S1);
    // A second claude on the session, started before the agent ended.
    rig.running(S1, demo_project::DIR, 1_000);
    assert_eq!(rig.row(S1).state, RowState::Working);
    rig.end(&agent);

    // The read from before the end is used again.
    assert_eq!(rig.row(S1).state, RowState::Ended);
    assert_eq!(rig.index.find(&id(S1)), row_of(false, true, false, demo()));
    assert_eq!(rig.reads(), 1);

    rig.clock.advance(SOURCE_TTL);

    assert_eq!(rig.row(S1).state, RowState::Waiting);
    assert_eq!(rig.index.find(&id(S1)), row_of(true, true, false, demo()));
    assert_eq!(rig.reads(), 2);
}

#[test]
fn pos_find_says_live_owned_and_host() {
    let rig = Setup::default().build();
    rig.agent(1, S1);
    rig.running(S1, demo_project::DIR, 10);
    rig.transcript(S2, demo_project::DIR, 1_000);
    // S3 stays in its pane, parked on the job that S4 runs.
    let mut host = live(S3);
    host.cwd = Some(demo_project::DIR.to_owned());
    host.parked_job = Some("job".to_owned());
    rig.entry(host);
    let mut child = live(S4);
    child.cwd = Some(demo_project::DIR.to_owned());
    child.background = true;
    child.job = Some("job".to_owned());
    rig.entry(child);

    assert_eq!(rig.index.find(&id(S1)), row_of(true, true, false, demo()));
    assert_eq!(rig.index.find(&id(S2)), row_of(false, false, false, demo()));
    assert_eq!(rig.index.find(&id(S3)), row_of(true, false, true, demo()));
    assert_eq!(rig.index.find(&id(S4)), row_of(true, false, false, demo()));
    let unknown = SessionId::from_random([9; 16]);
    assert_eq!(rig.index.find(&unknown), Ok(Found::Absent));
}

#[test]
fn pos_find_answers_for_a_session_of_any_age() {
    let rig = Setup::default().build();
    rig.transcript(S1, demo_project::DIR, 60 * DAY_MS);

    assert_eq!(rows(&rig.index.snapshot(&Removed::default())).len(), 0);
    assert_eq!(rig.index.find(&id(S1)), row_of(false, false, false, demo()));
}

#[test]
fn neg_an_old_transcript_without_a_conversation_is_absent() {
    let rig = Setup::default().build();
    rig.transcript(S1, demo_project::DIR, 60 * DAY_MS);
    rig.source.transcripts.lock().unwrap()[0]
        .facts
        .has_conversation = false;

    assert_eq!(rig.index.find(&id(S1)), Ok(Found::Absent));
}

#[test]
fn neg_an_unreadable_projects_folder_is_no_absence() {
    let rig = Setup::default().build();
    rig.agent(1, S1);
    rig.running(S2, demo_project::DIR, 10);
    rig.source.sources.lock().unwrap().transcripts_readable = false;

    assert_eq!(rig.index.find(&id(S3)), Err(IndexUnreadable));
    // A session that is found is no absence.
    assert_eq!(rig.index.find(&id(S2)), row_of(true, false, false, demo()));
    let snapshot = rig.index.snapshot(&Removed::default());
    let listed: Vec<_> = rows(&snapshot).into_iter().map(|r| r.session).collect();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&id(S1)) && listed.contains(&id(S2)));
    assert!(!snapshot.transcripts_readable);
}

#[test]
fn neg_find_cannot_tell_for_a_transcript_it_cannot_read() {
    let rig = Setup::default().build();
    rig.running(S1, demo_project::DIR, 10);
    rig.transcript(S1, demo_project::DIR, 1_000);
    rig.transcript(S2, demo_project::DIR, 1_000);
    rig.transcript(S3, demo_project::DIR, 60 * DAY_MS);
    let unreadable = [S1, S2, S3].map(id);
    rig.source.unreadable.lock().unwrap().extend(unreadable);

    for session in [S2, S3] {
        assert_eq!(
            rig.index.find(&id(session)),
            Err(IndexUnreadable),
            "{session}"
        );
    }
    // A session that runs has its row without its transcript.
    assert_eq!(rig.index.find(&id(S1)), row_of(true, false, false, demo()));
}

#[test]
fn neg_find_cannot_tell_when_session_files_were_not_read() {
    let causes: [fn(&mut Sources); 2] = [
        |sources| sources.sessions_readable = false,
        |sources| sources.skipped = 1,
    ];
    for cause in causes {
        let rig = three_sessions();
        // A transcript that is read and gives no row.
        rig.transcript(S4, demo_project::DIR, 60 * DAY_MS);
        rig.source.transcripts.lock().unwrap()[2]
            .facts
            .has_conversation = false;
        cause(&mut rig.source.sources.lock().unwrap());

        let unknown = SessionId::from_random([9; 16]);
        assert_eq!(rig.index.find(&unknown), Err(IndexUnreadable));
        assert_eq!(rig.index.find(&id(S4)), Err(IndexUnreadable));
    }
}

#[test]
fn pos_a_transcript_is_found_by_its_session_at_any_age() {
    let rig = Setup::default().build();
    rig.transcript(S1, demo_project::DIR, 60 * DAY_MS);

    let found = rig.index.transcript(&id(S1)).unwrap();

    assert_eq!(found.session, id(S1));
    assert_eq!(found.mtime_ms, rig.now() - 60 * DAY_MS);
}

#[test]
fn neg_a_session_without_a_transcript_has_none() {
    let rig = Setup::default().build();
    rig.running(S1, demo_project::DIR, 10);

    assert_eq!(rig.index.transcript(&id(S1)), None);
}

#[test]
fn pos_a_general_session_is_in_the_general_group() {
    let (folder, _) = other();
    let rig = Setup {
        general: Some(vec![id(S3)]),
        ..Setup::default()
    }
    .build();
    rig.transcript(S3, &folder, 60 * DAY_MS);
    rig.transcript(S1, &folder, 10);

    assert_eq!(rig.of(&GroupKey::General), [id(S3)]);
    rig.source.transcripts.lock().unwrap()[0].mtime_ms = rig.now();
    rig.clock.advance(Duration::from_secs(3));
    let snapshot = rig.index.snapshot(&Removed::default());
    let general = snapshot.groups.last().unwrap();
    assert_eq!(general.kind, GroupKind::General);
    assert_eq!(general.sessions[0].session, id(S3));
}

#[test]
fn neg_a_general_session_inside_a_listed_project_is_in_the_project() {
    let rig = Setup {
        general: Some(vec![id(S3)]),
        ..Setup::default()
    }
    .build();
    rig.transcript(S3, demo_project::DIR, 10);

    let snapshot = rig.index.snapshot(&Removed::default());

    assert_eq!(snapshot.groups.len(), 1);
    assert_eq!(snapshot.groups[0].sessions[0].session, id(S3));
    assert_eq!(rig.index.find(&id(S3)), row_of(false, false, false, demo()));
    assert_eq!(rig.of(&demo()), [id(S3)]);
    assert_eq!(rig.of(&GroupKey::General).len(), 0);
}

#[test]
fn neg_no_general_record_means_no_general_group_and_no_transcript() {
    let (folder, _) = other();
    let rig = Setup::default().build();
    rig.transcript(S3, &folder, 10);

    assert_eq!(rig.of(&GroupKey::General).len(), 0);
    let snapshot = rig.index.snapshot(&Removed::default());
    assert!(snapshot.groups.iter().all(|g| g.kind != GroupKind::General));
}

/// The scratchpad worktree `wt` of a session of the demo project, below `temp_root`.
fn scratchpad_cwd(temp_root: &Path) -> PathBuf {
    temp_root
        .join(slug(demo_project::DIR))
        .join(S1)
        .join("scratchpad")
        .join("wt")
}

#[test]
fn pos_a_scratchpad_session_is_in_its_project() {
    let temp_root = PathBuf::from(demo_project::sibling("t").0);
    let cwd = scratchpad_cwd(&temp_root);
    let mut git = FakeGit::default();
    git.gone.insert(cwd.clone());
    let rig = Setup {
        git: Arc::new(git),
        temp_root: Some(temp_root),
        ..Setup::default()
    }
    .build();
    rig.transcript(S1, cwd.to_str().unwrap(), 10);

    let snapshot = rig.index.snapshot(&Removed::default());

    assert_eq!(snapshot.groups.len(), 1);
    assert_eq!(snapshot.groups[0].key, demo());
    assert_eq!(
        snapshot.groups[0].sessions[0].worktree.as_deref(),
        Some("wt")
    );
    assert_eq!(rig.of(&demo()), [id(S1)]);
}

#[test]
fn neg_without_a_temp_root_a_gone_scratchpad_folder_is_its_own_group() {
    let temp_root = PathBuf::from(demo_project::sibling("t").0);
    let cwd = scratchpad_cwd(&temp_root);
    let mut git = FakeGit::default();
    git.gone.insert(cwd.clone());
    let rig = Setup {
        git: Arc::new(git),
        ..Setup::default()
    }
    .build();
    rig.transcript(S1, cwd.to_str().unwrap(), 10);

    let snapshot = rig.index.snapshot(&Removed::default());

    assert_eq!(snapshot.groups.last().unwrap().kind, GroupKind::Folder);
    assert_eq!(rig.of(&demo()).len(), 0);
}

#[test]
fn neg_a_scratchpad_folder_that_exists_is_grouped_by_its_own_git() {
    let temp_root = PathBuf::from(demo_project::sibling("t").0);
    let cwd = scratchpad_cwd(&temp_root);
    let (main, main_key) = demo_project::sibling("main");
    let linked = GitEntry::File {
        gitdir: Some(
            Path::new(&main)
                .join(".git")
                .join("worktrees")
                .join("wt")
                .to_string_lossy()
                .into_owned(),
        ),
        commondir: Some("../..".to_owned()),
    };
    let own = |entry: Option<GitEntry>| {
        let mut git = FakeGit::default();
        git.entries.extend(entry.map(|entry| (cwd.clone(), entry)));
        let rig = Setup {
            git: Arc::new(git),
            temp_root: Some(temp_root.clone()),
            ..Setup::default()
        }
        .build();
        rig.transcript(S1, cwd.to_str().unwrap(), 10);
        rig.index
            .snapshot(&Removed::default())
            .groups
            .last()
            .unwrap()
            .key
            .clone()
    };

    assert_eq!(own(Some(linked)), GroupKey::Project(main_key));
    let itself = nika_platform::paths::project_key_for(&cwd).unwrap();
    assert_eq!(own(None), GroupKey::Project(itself));
}

#[test]
fn pos_transcripts_of_a_project_have_no_age_limit() {
    let (folder, _) = other();
    let rig = Setup::default().build();
    rig.transcript(S1, demo_project::DIR, 60 * DAY_MS);
    rig.transcript(S2, demo_project::DIR, 10);
    rig.transcript(S3, &folder, 10);

    assert_eq!(rig.of(&demo()), [id(S2), id(S1)]);
    let listed: Vec<_> = rows(&rig.index.snapshot(&Removed::default()))
        .into_iter()
        .map(|r| r.session)
        .collect();
    assert_eq!(listed, [id(S2), id(S3)]);
}

#[test]
fn pos_transcripts_of_a_project_hold_its_agents_and_the_host_of_a_child() {
    let (folder, _) = other();
    let rig = Setup::default().build();
    // An agent of the project, whose session ran in another folder.
    rig.agent(1, S1);
    rig.transcript(S1, &folder, 10);
    let mut host = live(S2);
    host.cwd = Some(demo_project::DIR.to_owned());
    host.parked_job = Some("job".to_owned());
    rig.entry(host);
    let mut child = live(S3);
    child.cwd = Some(demo_project::DIR.to_owned());
    child.background = true;
    child.job = Some("job".to_owned());
    rig.entry(child);
    rig.transcript(S2, demo_project::DIR, 20);
    rig.transcript(S3, demo_project::DIR, 5);

    assert_eq!(rig.of(&demo()), [id(S3), id(S1), id(S2)]);
}

/// Twenty subagents with long descriptions.
fn many_subagents() -> Vec<Sub> {
    (0..20)
        .map(|n| Sub {
            row: SubagentRow {
                id: SubagentId::parse(&format!("a{n}")).unwrap(),
                label: "agent".to_owned(),
                description: Some("d".repeat(300)),
                model: None,
                state: SubagentState::Finished,
                last_activity: None,
            },
            finished: true,
        })
        .collect()
}

fn numbered(number: u32) -> String {
    format!("{number:08x}-1111-4111-8111-111111111111")
}

/// A transcript with a long title and twenty subagents, written `age_ms` ago.
fn heavy(rig: &Rig, session: &str, age_ms: u64) {
    rig.transcript(session, demo_project::DIR, age_ms);
    let mut transcripts = rig.source.transcripts.lock().unwrap();
    transcripts.last_mut().unwrap().facts.ai_title = Some("t".repeat(300));
    let mut sources = rig.source.sources.lock().unwrap();
    sources.subs.insert(id(session), many_subagents());
}

#[test]
fn neg_a_snapshot_over_the_budget_drops_the_oldest_ended_rows_and_counts_them() {
    let rig = Setup::default().build();
    for n in 0..600 {
        heavy(&rig, &numbered(n), u64::from(n) * 1_000);
    }
    // The three live rows are the least recently active of all: an agent, an outside session and
    // an ended agent that runs again.
    let again = rig.agent(2, &numbered(602));
    rig.end(&again);
    rig.agent(1, &numbered(600));
    for n in 600..603 {
        heavy(&rig, &numbered(n), 6 * DAY_MS);
        let mut entry = live(&numbered(n));
        entry.cwd = Some(demo_project::DIR.to_owned());
        entry.started_at = Some(rig.now() + 1);
        rig.entry(entry);
    }

    let snapshot = rig.index.snapshot(&Removed::default());

    let kept = rows(&snapshot);
    assert!(serde_json::to_vec(&snapshot).unwrap().len() <= SNAPSHOT_MAX);
    assert!(serde_json::to_vec(&snapshot).unwrap().len() > SNAPSHOT_MAX - 20_000);
    assert_eq!(kept.len() + usize::try_from(snapshot.more).unwrap(), 603);
    let ids: Vec<_> = kept.iter().map(|r| r.session.clone()).collect();
    for n in 600..603 {
        assert!(ids.contains(&id(&numbered(n))), "live row {n}");
    }
    // What is kept of the rest is the newest.
    let ended = u32::try_from(kept.len() - 3).unwrap();
    assert!((1..600).contains(&ended));
    for n in 0..ended {
        assert!(ids.contains(&id(&numbered(n))), "row {n}");
    }
}

/// A transcript of `session` eight days old, with a title and a context.
fn stale(rig: &Rig, session: &str) {
    rig.transcript(session, demo_project::DIR, 8 * DAY_MS);
    let mut transcripts = rig.source.transcripts.lock().unwrap();
    let facts = &mut transcripts.last_mut().unwrap().facts;
    facts.custom_title = Some("kept title".to_owned());
    facts.context = Some(SeenContext {
        tokens: 1_000,
        model: Some(ModelId::parse("claude-haiku-5-5").unwrap()),
    });
}

#[test]
fn pos_a_running_or_owned_session_has_its_title_and_context_at_any_age() {
    let rig = Setup::default().build();
    let ended = rig.agent(1, S2);
    rig.end(&ended);
    stale(&rig, S1);
    rig.running(S1, demo_project::DIR, 10);
    stale(&rig, S2);
    stale(&rig, S3);
    let report = Reported {
        name: "demo".to_owned(),
        status: Some("STATUS: DONE".to_owned()),
        rc: Some(0),
        has_file: true,
    };
    let mut sources = rig.source.sources.lock().unwrap();
    sources.reports.insert(id(S2), report);
    drop(sources);

    for session in [S1, S2] {
        let row = rig.row(session);
        assert_eq!(row.title.as_deref(), Some("kept title"), "{session}");
        assert_eq!(row.context.map(|c| c.tokens), Some(1_000), "{session}");
    }
    assert!(rig.row(S2).report.is_some());
    // The third, ended and nobody's, is not read and not listed.
    assert_eq!(rows(&rig.index.snapshot(&Removed::default())).len(), 2);
    assert_eq!(rig.source.taken.load(Ordering::SeqCst), 2);
}

#[test]
fn pos_an_agent_started_between_two_reads_gets_its_facts_at_the_next() {
    let rig = Setup::default().build();
    stale(&rig, S1);
    rig.index.snapshot(&Removed::default());
    rig.agent(1, S1);

    assert_eq!(rig.row(S1).title, None);
    rig.clock.advance(Duration::from_secs(3));
    assert_eq!(rig.row(S1).title.as_deref(), Some("kept title"));
}

/// The size of `snapshot` as the app gets it.
fn encoded(snapshot: &Snapshot) -> usize {
    serde_json::to_vec(snapshot).unwrap().len()
}

/// Twenty subagents whose label, description and model are as long as a row keeps them, each
/// letter two bytes.
fn long_subagents() -> Vec<Sub> {
    let mut subs = many_subagents();
    for sub in &mut subs {
        sub.row.label = "é".repeat(80);
        sub.row.description = Some("é".repeat(300));
        sub.row.model = Some("é".repeat(80));
    }
    subs
}

/// A live outside session, started `ago_ms` ago, with long subagents.
fn crowded(rig: &Rig, session: &str, ago_ms: u64) {
    rig.transcript(session, demo_project::DIR, ago_ms);
    rig.running(session, demo_project::DIR, ago_ms);
    let mut sources = rig.source.sources.lock().unwrap();
    sources.subs.insert(id(session), long_subagents());
}

#[test]
fn neg_live_rows_over_the_budget_give_up_their_subagents_oldest_first() {
    let rig = Setup::default().build();
    for n in 0..60 {
        crowded(&rig, &numbered(n), u64::from(n) * 1_000);
    }
    rig.agent(1, &numbered(60));
    crowded(&rig, &numbered(60), 0);

    let snapshot = rig.index.snapshot(&Removed::default());

    let kept = rows(&snapshot);
    assert!(encoded(&snapshot) <= SNAPSHOT_MAX);
    assert_eq!((kept.len(), snapshot.more), (61, 0));
    for row in &kept {
        let shown = u32::try_from(row.subagents.len()).unwrap();
        assert_eq!(shown + row.subagents_more, 20);
    }
    let emptied = |n: u32| {
        let session = id(&numbered(n));
        let row = kept.iter().find(|row| row.session == session).unwrap();
        row.subagents.is_empty()
    };
    // The oldest gave theirs up, the newest kept them.
    assert!(emptied(59) && !emptied(0));
}

#[test]
fn neg_live_rows_no_agent_owns_leave_last_and_oldest_first() {
    let rig = Setup::default().build();
    for n in 0..2_000 {
        rig.transcript(&numbered(n), demo_project::DIR, u64::from(n) * 1_000);
        rig.running(&numbered(n), demo_project::DIR, u64::from(n) * 1_000);
    }
    for seen in rig.source.transcripts.lock().unwrap().iter_mut() {
        seen.facts.ai_title = Some("é".repeat(300));
    }
    // The owned one is the oldest of all.
    rig.agent(1, &numbered(2_000));
    rig.transcript(&numbered(2_000), demo_project::DIR, 6 * DAY_MS);

    let snapshot = rig.index.snapshot(&Removed::default());

    let kept: Vec<_> = rows(&snapshot).into_iter().map(|r| r.session).collect();
    assert!(encoded(&snapshot) <= SNAPSHOT_MAX);
    assert!(snapshot.more > 0);
    assert_eq!(kept.len() + usize::try_from(snapshot.more).unwrap(), 2_001);
    assert!(kept.contains(&id(&numbered(2_000))));
    let outside = u32::try_from(kept.len() - 1).unwrap();
    for n in 0..outside {
        assert!(kept.contains(&id(&numbered(n))), "row {n}");
    }
}

#[test]
fn neg_a_snapshot_cut_at_the_budget_still_fits_one_event_frame() {
    let rig = Setup::default().build();
    for n in 0..2_000 {
        rig.transcript(&numbered(n), demo_project::DIR, u64::from(n) * 1_000);
        rig.running(&numbered(n), demo_project::DIR, u64::from(n) * 1_000);
    }
    for seen in rig.source.transcripts.lock().unwrap().iter_mut() {
        seen.facts.ai_title = Some("é".repeat(300));
    }
    let snapshot = rig.index.snapshot(&Removed::default());
    assert!(snapshot.more > 0);
    assert!(encoded(&snapshot) <= SNAPSHOT_MAX);

    let event = Event {
        ev: Topic::Agents.name().to_owned(),
        seq: u64::MAX,
        data: serde_json::to_value(&snapshot).unwrap(),
    };

    let frame = serde_json::to_vec(&event).unwrap().len();
    assert!(
        frame <= usize::try_from(MAX_FRAME_BYTES).unwrap(),
        "{frame}"
    );
}

#[test]
fn neg_a_folder_group_that_lost_all_its_rows_to_the_budget_is_gone() {
    let (folder, _) = other();
    let rig = Setup::default().build();
    for n in 0..200 {
        heavy(&rig, &numbered(n), u64::from(n) * 1_000);
    }
    rig.transcript(S3, &folder, 6 * DAY_MS);

    let snapshot = rig.index.snapshot(&Removed::default());

    assert_eq!(snapshot.groups.len(), 1);
    assert!(snapshot.more > 0);
}

#[test]
fn pos_each_folder_is_looked_up_once_per_snapshot() {
    let count = |sessions: u32| {
        let git = Arc::new(FakeGit::default());
        let rig = Setup {
            git: git.clone(),
            ..Setup::default()
        }
        .build();
        for n in 0..sessions {
            rig.running(&numbered(n), demo_project::DIR, 10);
        }
        rig.index.snapshot(&Removed::default());
        git.asked.load(Ordering::SeqCst)
    };

    assert_eq!(count(50), count(1));
}

#[test]
fn pos_no_claude_folder_is_a_read_that_lists_nothing_and_says_so() {
    let owned = BTreeSet::from([id(S1)]);

    let sources = NoSource.read(0, &owned);

    assert!(sources.live.is_empty() && sources.seen.is_empty() && sources.files.is_empty());
    assert!(!sources.sessions_readable && !sources.transcripts_readable);
}

#[test]
fn neg_no_claude_folder_has_no_transcript_to_give() {
    let file = TranscriptRef {
        session: id(S1),
        path: PathBuf::from("one.jsonl"),
        mtime_ms: 1,
        size: 1,
    };

    assert!(NoSource.all().found.is_empty());
    assert!(NoSource.one(&file).is_none());
}

/// What was removed: these sessions and folders, all at `at`.
fn removed(sessions: &[&str], groups: &[&ProjectKey], at: u64) -> Removed {
    Removed {
        sessions: sessions.iter().map(|s| (id(s), at)).collect(),
        groups: groups.iter().map(|key| ((*key).clone(), at)).collect(),
    }
}

fn shown(snapshot: &Snapshot) -> Vec<SessionId> {
    rows(snapshot).into_iter().map(|row| row.session).collect()
}

#[test]
fn pos_removed_rows_are_out_and_counted() {
    let rig = Setup::default().build();
    rig.running(S1, demo_project::DIR, 10);
    rig.transcript(S2, demo_project::DIR, 1_000);
    rig.transcript(S3, demo_project::DIR, 2_000);

    let snapshot = rig.index.snapshot(&removed(&[S1, S2], &[], rig.now()));

    assert_eq!(shown(&snapshot), [id(S3)]);
    assert_eq!((snapshot.groups[0].hidden, snapshot.hidden), (2, 2));
}

#[test]
fn pos_a_removed_folder_is_out_as_a_whole() {
    let (folder, key) = other();
    let rig = Setup::default().build();
    for (session, age) in [(S1, 1_000), (S2, 2_000), (S3, 3_000)] {
        rig.transcript(session, &folder, age);
    }

    for by_id in [&[][..], &[S1][..]] {
        let snapshot = rig.index.snapshot(&removed(by_id, &[&key], rig.now()));

        // The demo project stays, empty; the folder is gone; each row counts once.
        assert_eq!(snapshot.groups.len(), 1, "{by_id:?}");
        assert_eq!(snapshot.groups[0].key, demo());
        assert_eq!((snapshot.groups[0].hidden, snapshot.hidden), (0, 3));
    }
}

#[test]
fn pos_what_a_removal_never_hides() {
    let (folder, folder_key) = other();
    let rig = Setup::default().build();
    let agent = rig.agent(1, S1);
    rig.running(S1, demo_project::DIR, 10);
    rig.transcript(S2, demo_project::DIR, 1_000);
    rig.running(S3, &folder, 500);
    let now = rig.now();
    let demo_key = demo_project::key();

    // A live agent of nika's, and a row of a listed project by a folder entry.
    let snapshot = rig.index.snapshot(&removed(&[S1], &[&demo_key], now));
    assert!(shown(&snapshot).contains(&id(S1)) && shown(&snapshot).contains(&id(S2)));
    assert_eq!(snapshot.hidden, 0);

    // S3 started 500 ms ago: after the removal it shows, at the very time it is out.
    let after = rig.index.snapshot(&removed(&[], &[&folder_key], now - 501));
    assert!(shown(&after).contains(&id(S3)));
    assert_eq!(after.hidden, 0);
    let exact = rig.index.snapshot(&removed(&[], &[&folder_key], now - 500));
    assert!(!shown(&exact).contains(&id(S3)));
    assert_eq!(exact.hidden, 1);

    // An ended agent is no live one.
    rig.end(&agent);
    let ended = rig.index.snapshot(&removed(&[S1], &[], now));
    assert!(!shown(&ended).contains(&id(S1)));
    assert_eq!(ended.hidden, 1);
}

#[test]
fn neg_a_folder_row_without_a_start_time_is_judged_by_its_last_activity() {
    let (folder, key) = other();
    let rig = Setup::default().build();
    rig.transcript(S1, &folder, 1_000);
    let now = rig.now();

    let before = rig.index.snapshot(&removed(&[], &[&key], now - 1_001));
    assert_eq!(shown(&before), [id(S1)]);
    let at = rig.index.snapshot(&removed(&[], &[&key], now - 1_000));
    assert_eq!(shown(&at), []);
}

#[test]
fn pos_a_row_whose_host_was_removed_is_out() {
    let rig = Setup::default().build();
    let mut host = live(S3);
    host.cwd = Some(demo_project::DIR.to_owned());
    host.parked_job = Some("job".to_owned());
    rig.entry(host);
    let mut child = live(S4);
    child.cwd = Some(demo_project::DIR.to_owned());
    child.background = true;
    child.job = Some("job".to_owned());
    rig.entry(child);
    assert_eq!(shown(&rig.index.snapshot(&Removed::default())), [id(S4)]);

    let snapshot = rig.index.snapshot(&removed(&[S3], &[], rig.now()));

    assert_eq!(shown(&snapshot), []);
    assert_eq!(snapshot.hidden, 1);
}

#[test]
fn pos_an_old_session_resumed_outside_shows_while_it_runs() {
    let (folder, key) = other();
    let resumed = |running: bool| {
        let rig = Setup::default().build();
        let now = rig.now();
        rig.transcript(S1, &folder, 1_000);
        rig.source.transcripts.lock().unwrap()[0].facts.started_at = Some(now - 5 * DAY_MS);
        if running {
            rig.running(S1, &folder, 600_000);
        }
        shown(&rig.index.snapshot(&removed(&[], &[&key], now - DAY_MS)))
    };

    assert_eq!(resumed(true), [id(S1)]);
    assert_eq!(resumed(false), []);

    // The same for an ended agent of nika's whose session was removed by id.
    let rig = Setup::default().build();
    let agent = rig.agent(1, S1);
    rig.transcript(S1, demo_project::DIR, 1_000);
    rig.end(&agent);
    let gone = removed(&[S1], &[], rig.now());
    assert_eq!(shown(&rig.index.snapshot(&gone)), []);
    rig.clock.advance(SOURCE_TTL);
    rig.running(S1, demo_project::DIR, 10);
    assert_eq!(shown(&rig.index.snapshot(&gone)), [id(S1)]);
}

#[test]
fn neg_a_removal_does_not_touch_find_or_history() {
    let rig = three_sessions();
    let snapshot = rig.index.snapshot(&removed(&[S1, S2, S3], &[], rig.now()));
    assert_eq!(shown(&snapshot), []);

    assert_eq!(rig.index.find(&id(S2)), row_of(false, false, false, demo()));
    assert_eq!(rig.index.transcript(&id(S2)).unwrap().session, id(S2));
    assert_eq!(rig.of(&demo()), [id(S2), id(S3)]);
}

#[test]
fn neg_the_snapshot_carries_counts_only() {
    let (folder, key) = other();
    let rig = Setup::default().build();
    rig.transcript(S1, &folder, 1_000);
    rig.transcript(S2, demo_project::DIR, 2_000);

    let snapshot = rig.index.snapshot(&removed(&[S2], &[&key], rig.now()));

    let sent = serde_json::to_string(&snapshot).unwrap();
    assert_eq!(snapshot.hidden, 2);
    for gone in [S1, S2, key.as_str()] {
        assert!(!sent.contains(gone), "{gone}");
    }
}

#[test]
fn pos_a_folder_is_climbed_once_per_read_of_the_files() {
    let git = Arc::new(FakeGit::default());
    let rig = Setup {
        git: git.clone(),
        ..Setup::default()
    }
    .build();
    rig.running(S1, demo_project::DIR, 10);
    rig.index.snapshot(&Removed::default());
    let once = git.asked.load(Ordering::SeqCst);
    assert!(once > 0);

    rig.clock.advance(Duration::from_millis(1_000));
    rig.index.snapshot(&Removed::default());
    rig.clock.advance(Duration::from_millis(1_000));
    rig.index.snapshot(&Removed::default());
    rig.index.find(&id(S1)).unwrap();
    assert_eq!(git.asked.load(Ordering::SeqCst), once, "inside the 3 s");

    rig.clock.advance(SOURCE_TTL);
    rig.index.snapshot(&Removed::default());
    assert_eq!(git.asked.load(Ordering::SeqCst), 2 * once, "a new read");
}

#[test]
fn neg_a_folder_over_the_limit_is_not_stated() {
    let temp_root = PathBuf::from(demo_project::sibling("t").0);
    let long = format!("{}/{}", demo_project::DIR, "a".repeat(CWD_MAX));
    let git = Arc::new(FakeGit::default());
    let rig = Setup {
        git: git.clone(),
        temp_root: Some(temp_root),
        ..Setup::default()
    }
    .build();
    rig.transcript(S1, &long, 10);

    assert_eq!(rows(&rig.index.snapshot(&Removed::default())).len(), 1);

    assert!(git.longest_stat.load(Ordering::SeqCst) <= CWD_MAX);
}

impl Rig {
    fn walks(&self) -> u32 {
        self.source.walks.load(Ordering::SeqCst)
    }
}

/// An outside host of the demo project that stays in its pane, parked on the job its child runs.
fn host_and_child(rig: &Rig, host_session: &str, child_session: &str) {
    let mut host = live(host_session);
    host.cwd = Some(demo_project::DIR.to_owned());
    host.parked_job = Some("job".to_owned());
    rig.entry(host);
    let mut child = live(child_session);
    child.cwd = Some(demo_project::DIR.to_owned());
    child.background = true;
    child.job = Some("job".to_owned());
    rig.entry(child);
}

#[test]
fn pos_find_answers_the_group_of_each_row() {
    let (folder, folder_key) = other();
    let rig = Setup {
        general: Some(vec![id(S3)]),
        ..Setup::default()
    }
    .build();
    rig.transcript(S1, demo_project::DIR, 10);
    rig.transcript(S2, &folder, 10);
    let (gone, _) = demo_project::sibling("elsewhere");
    rig.transcript(S3, &gone, 10);

    let group = |session| match rig.index.find(&id(session)) {
        Ok(Found::Row { group, .. }) => group,
        other => panic!("{other:?}"),
    };
    assert_eq!(group(S1), demo());
    assert_eq!(group(S2), GroupKey::Project(folder_key));
    assert_eq!(group(S3), GroupKey::General);
}

#[test]
fn neg_the_agents_are_read_before_claudes_files() {
    let rig = Setup::default().build();
    let agent = rig.agent(1, S1);
    rig.running(S1, demo_project::DIR, 10_000);
    let (sessions, now) = (rig.sessions.clone(), rig.now());
    *rig.source.during_read.lock().unwrap() = Some(Box::new(move || {
        let ended = AgentEvent::Exited { code: Some(0) };
        sessions.apply(&agent, ended, None, now).unwrap();
    }));

    // The entry is the ended process's own: it was there when the agent still ran.
    assert_eq!(rig.index.find(&id(S1)), row_of(false, true, false, demo()));
}

#[test]
fn pos_the_sessions_that_always_show_are_the_running_rows_of_agents() {
    let rig = Setup::default().build();
    rig.agent(1, S3);
    host_and_child(&rig, S3, S4);
    let ended = rig.agent(2, S1);
    rig.end(&ended);
    rig.clock.advance(SOURCE_TTL);
    rig.running(S1, demo_project::DIR, 10);
    rig.running(S2, demo_project::DIR, 10);

    assert_eq!(
        rig.index.always_shown(),
        BTreeSet::from([id(S1), id(S3), id(S4)]),
        "a resumed agent, a host and its child, not an outside session"
    );
}

#[test]
fn neg_an_ended_agent_and_an_outside_session_can_be_left_out() {
    let rig = Setup::default().build();
    let ended = rig.agent(1, S1);
    rig.end(&ended);
    rig.running(S2, demo_project::DIR, 10);
    host_and_child(&rig, S3, S4);

    assert_eq!(rig.index.always_shown(), BTreeSet::new());
}

#[test]
fn pos_folders_of_the_last_sources_need_no_walk() {
    let (folder, key) = other();
    let rig = Setup::default().build();
    for session in [S1, S2] {
        rig.transcript(session, &folder, 10);
    }
    rig.transcript(S3, &folder, 20);

    let found = rig.index.folders(std::slice::from_ref(&key));

    let info = &found.found[&key];
    assert_eq!((info.name.as_str(), info.sessions), ("other", 3));
    assert_eq!(info.dir, folder);
    assert!(found.readable);
    assert_eq!(rig.walks(), 0);
}

#[test]
fn pos_a_listed_project_is_known_without_a_walk() {
    let rig = Setup::default().build();

    let found = rig.index.folders(&[demo_project::key()]);

    let info = &found.found[&demo_project::key()];
    assert_eq!((info.name.as_str(), info.sessions), ("demo", 0));
    assert_eq!(rig.walks(), 0);
}

#[test]
fn pos_an_old_folder_is_found_by_one_walk() {
    let (folder, key) = other();
    let (older, older_key) = demo_project::sibling("older");
    let rig = Setup::default().build();
    rig.transcript(S1, &folder, 60 * DAY_MS);
    rig.transcript(S2, &older, 90 * DAY_MS);

    let found = rig.index.folders(&[key.clone(), older_key.clone()]);

    assert_eq!(found.found[&key].sessions, 1);
    assert_eq!(found.found[&older_key].sessions, 1);
    assert_eq!(rig.walks(), 1);
}

#[test]
fn neg_a_missing_folder_is_absent_only_when_the_walk_was_whole() {
    let (folder, _) = other();
    let (_, missing) = demo_project::sibling("missing");
    let rig = Setup::default().build();
    rig.transcript(S1, &folder, 60 * DAY_MS);
    rig.transcript(S2, &folder, 61 * DAY_MS);
    let ask = || rig.index.folders(std::slice::from_ref(&missing));

    assert!(ask().found.is_empty() && ask().readable);
    *rig.source.walk_max.lock().unwrap() = Some(1);
    assert!(!ask().readable, "the walk was cut");
    *rig.source.walk_max.lock().unwrap() = None;
    rig.source.sources.lock().unwrap().transcripts_readable = false;
    rig.clock.advance(SOURCE_TTL);
    assert!(!ask().readable, "the folder was not listed");
}

#[test]
fn neg_the_unknown_folder_is_no_folder() {
    let rig = Setup::default().build();
    rig.transcript(S1, "relative", 10);
    let unknown = rig.index.unknown_folder();

    let found = rig.index.folders(std::slice::from_ref(&unknown));

    assert!(found.found.is_empty());
}

#[test]
fn pos_labels_name_sessions_of_any_age_and_their_project() {
    let rig = Setup {
        general: Some(vec![id(S3)]),
        ..Setup::default()
    }
    .build();
    let (gone, _) = demo_project::sibling("elsewhere");
    rig.transcript(S1, demo_project::DIR, 10);
    rig.transcript(S2, demo_project::DIR, 60 * DAY_MS);
    rig.transcript(S3, &gone, 10);
    for seen in rig.source.transcripts.lock().unwrap().iter_mut() {
        seen.facts.custom_title = Some("fix\u{7}  it".to_owned());
    }

    let labels = rig.index.labels(&[id(S1), id(S2), id(S3)]);

    for (session, project) in [(S1, "demo"), (S2, "demo"), (S3, "general")] {
        let label = &labels[&id(session)];
        assert_eq!(label.name, "fix it", "{session}");
        assert_eq!(label.project.as_deref(), Some(project), "{session}");
    }
}

#[test]
fn neg_labels_say_nothing_of_a_session_nobody_knows() {
    let rig = three_sessions();

    let labels = rig.index.labels(&[id(S4)]);

    assert!(labels.is_empty());
}

#[test]
fn neg_a_poisoned_cache_of_folders_still_answers() {
    let rig = three_sessions();
    let before = rows(&rig.index.snapshot(&Removed::default()));

    rig.index.poison_places();

    assert_eq!(rows(&rig.index.snapshot(&Removed::default())), before);
}
