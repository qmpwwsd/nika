//! The ops of the removed list, over the real index, agent table and project list, a fake of
//! Claude's files and a fake of the list's file. That a removal did something is read from the
//! snapshot of the index, never from the file alone.
//!
//! Over 400 lines: the cases of one feature, which share their rig.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};
use nika_kernel::ops::OpName;
use nika_kernel::proto::Request;
use nika_platform::paths::{Paths, project_key_for, project_key_of_text};
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::{Value, json};

use super::app::HiddenService;
use super::domain::HiddenFile;
use super::domain::store::{Target, add, encode, parse};
use super::infra::fake::FakeHiddenFile;
use super::infra::file::HiddenStore;
use super::register;
use crate::features::index::{
    FakeGit, FakeSource, Index, IndexPorts, Live, NoGeneral, Removed, SOURCE_TTL, live, seen,
};
use crate::features::projects::{OsFolders, Projects, ProjectsSection};
use crate::features::sessions::{AgentEvent, AgentRecord, AgentRole, AgentState, Sessions};
use crate::features::settings::{SettingsSection, SettingsService};
use crate::shared::clock::{Clock, FakeClock};
use crate::shared::config_fixture::ConfigDir;
use crate::shared::demo_project;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, RequestCtx};

const S1: &str = "11111111-1111-4111-8111-111111111111";
const S2: &str = "22222222-2222-4222-8222-222222222222";
const S3: &str = "33333333-3333-4333-8333-333333333333";
const S4: &str = "44444444-4444-4444-8444-444444444444";
const S9: &str = "99999999-9999-4999-8999-999999999999";
const DAY_MS: u64 = 86_400_000;
const HOME: &str = if cfg!(windows) { r"C:\h" } else { "/h" };
const OLD: &str = if cfg!(windows) {
    r"C:\h\w\old"
} else {
    "/h/w/old"
};
const OLD_SHOWN: &str = if cfg!(windows) { r"~\w\old" } else { "~/w/old" };

fn session(text: &str) -> SessionId {
    SessionId::parse(text).unwrap()
}

struct Rig {
    _config: ConfigDir,
    clock: Arc<FakeClock>,
    source: Arc<FakeSource>,
    sessions: Arc<Sessions>,
    index: Arc<Index>,
    hidden: Arc<HiddenService>,
    file: Arc<FakeHiddenFile>,
    table: OpTable,
}

fn rig() -> Rig {
    let file = Arc::new(FakeHiddenFile::default());
    rig_over(file.clone(), file)
}

/// The rig whose service keeps its list in `port`; `file` stays unused when `port` is another.
fn rig_over(port: Arc<dyn HiddenFile>, file: Arc<FakeHiddenFile>) -> Rig {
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
        home: Some(HOME.to_owned()),
        temp_root: None,
    }));
    let hidden = Arc::new(HiddenService::new(
        port,
        index.clone(),
        projects,
        clock.clone(),
    ));
    let table = register(OpTable::new(), &hidden);
    Rig {
        _config: config,
        clock,
        source,
        sessions,
        index,
        hidden,
        file,
        table,
    }
}

impl Rig {
    fn now(&self) -> u64 {
        self.clock.unix_ms()
    }

    fn ask(&self, op: OpName, args: Value) -> Result<Value, ErrorBody> {
        let entry = self.table.get(op).unwrap();
        (entry.check)(&args)?;
        let mut ctx = RequestCtx::new(ConnInfo::test());
        ctx.req = Some(Request {
            v: 1,
            id: 1,
            op: op.as_str().to_owned(),
            args,
        });
        (entry.run)(&ctx)
    }

    fn remove(&self, session: &str) -> Result<Value, ErrorBody> {
        self.ask(OpName::SessionRemove, json!({"session": session}))
    }

    fn remove_group(&self, key: &ProjectKey) -> Result<Value, ErrorBody> {
        self.ask(OpName::GroupRemove, json!({"group": key}))
    }

    fn list(&self) -> Value {
        self.ask(OpName::HiddenList, json!({})).unwrap()
    }

    /// A transcript of `session` in `cwd`, written `age_ms` ago.
    fn transcript(&self, session_id: &str, cwd: &str, age_ms: u64) {
        let mut one = seen(session_id);
        one.mtime_ms = self.now() - age_ms;
        one.facts.cwd = Some(cwd.to_owned());
        self.source.transcripts.lock().unwrap().push(one);
    }

    fn entry(&self, session_id: &str, cwd: &str, change: impl FnOnce(&mut Live)) {
        let mut entry = live(session_id);
        entry.cwd = Some(cwd.to_owned());
        entry.started_at = Some(self.now());
        change(&mut entry);
        self.source.sources.lock().unwrap().live.push(entry);
    }

    fn agent(&self, number: u8, project: ProjectKey, session_id: &str) -> AgentId {
        let agent = AgentId::from_bytes([number; 8]);
        self.sessions
            .insert(AgentRecord {
                id: agent.clone(),
                project,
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

    fn end(&self, agent: &AgentId) {
        let ended = AgentEvent::Exited { code: Some(0) };
        self.sessions.apply(agent, ended, None, self.now()).unwrap();
    }

    /// The sessions the next snapshot shows.
    fn shown(&self) -> Vec<SessionId> {
        let snapshot = self.index.snapshot(&self.hidden.removed());
        let groups = snapshot.groups.iter();
        let rows = groups.flat_map(|group| &group.sessions);
        let mut shown: Vec<SessionId> = rows.map(|row| row.session.clone()).collect();
        shown.sort();
        shown
    }

    fn writes(&self) -> u32 {
        self.file.writes.load(Ordering::SeqCst)
    }

    fn walks(&self) -> u32 {
        self.source.walks.load(Ordering::SeqCst)
    }

    /// Puts `targets` into the list's file, each removed `ago_ms` ago.
    fn seed(&self, targets: impl IntoIterator<Item = (Target, u64)>) {
        let mut removed = Removed::default();
        for (target, ago_ms) in targets {
            add(&mut removed, target, self.now() - ago_ms);
        }
        self.file.save(&encode(&removed)).unwrap();
        self.file.writes.store(0, Ordering::SeqCst);
    }

    fn stored(&self) -> Removed {
        let bytes = self.file.load().unwrap().unwrap_or_default();
        parse(&bytes, self.now()).0
    }
}

fn refused(answer: Result<Value, ErrorBody>) -> (ErrorCode, Option<String>) {
    let error = answer.unwrap_err();
    (error.code, error.reason)
}

fn not_found() -> (ErrorCode, Option<String>) {
    (ErrorCode::NotFound, None)
}

fn conflict(reason: &str) -> (ErrorCode, Option<String>) {
    (ErrorCode::Conflict, Some(reason.to_owned()))
}

#[test]
fn pos_an_ended_session_is_removed_and_shown_again() {
    let rig = rig();
    let agent = rig.agent(1, demo_project::key(), S1);
    rig.transcript(S1, demo_project::DIR, 1_000);
    rig.end(&agent);
    assert_eq!(rig.shown(), [session(S1)]);

    assert_eq!(rig.remove(S1), Ok(json!({"hidden": true, "dropped": 0})));
    assert_eq!(rig.shown(), []);

    let back = rig.ask(OpName::SessionUnhide, json!({"session": S1}));
    assert_eq!(back, Ok(json!({"hidden": false})));
    assert_eq!(rig.shown(), [session(S1)]);
}

#[test]
fn pos_a_live_outside_session_can_be_removed() {
    let rig = rig();
    rig.entry(S1, demo_project::DIR, |_| {});
    assert_eq!(rig.shown(), [session(S1)]);

    assert_eq!(rig.remove(S1), Ok(json!({"hidden": true, "dropped": 0})));

    assert_eq!(rig.shown(), []);
}

#[test]
fn neg_a_live_agent_is_a_conflict() {
    let rig = rig();
    rig.agent(1, demo_project::key(), S1);
    assert_eq!(rig.shown(), [session(S1)]);
    // S2's agent starts after that read of Claude's files.
    rig.agent(2, demo_project::key(), S2);

    for live in [S1, S2] {
        assert_eq!(refused(rig.remove(live)), conflict("live"), "{live}");
    }

    assert_eq!(rig.writes(), 0);
    assert_eq!(rig.source.reads.load(Ordering::SeqCst), 1);
    // The store refuses it too: an agent may start between the look and the write.
    let direct = rig.hidden.remove(Target::Session(session(S1)));
    assert_eq!(refused(direct.map(|n| json!(n))), conflict("live"));
    assert_eq!(rig.writes(), 0);
}

#[test]
fn neg_a_resumed_agent_and_the_child_of_a_live_host_are_conflicts() {
    let rig = rig();
    let ended = rig.agent(1, demo_project::key(), S1);
    rig.end(&ended);
    rig.clock.advance(SOURCE_TTL);
    rig.entry(S1, demo_project::DIR, |_| {});
    rig.agent(2, demo_project::key(), S3);
    rig.entry(S3, demo_project::DIR, |host| {
        host.parked_job = Some("job".to_owned());
    });
    rig.entry(S4, demo_project::DIR, |child| {
        child.background = true;
        child.job = Some("job".to_owned());
    });

    assert_eq!(refused(rig.remove(S1)), conflict("live"), "resumed outside");
    assert_eq!(refused(rig.remove(S4)), conflict("live"), "the child");
    assert_eq!(refused(rig.remove(S3)), not_found(), "its host");
    assert_eq!(rig.writes(), 0);
}

#[test]
fn neg_unknown_ids_and_hosts_are_not_found() {
    let rig = rig();
    rig.entry(S3, demo_project::DIR, |host| {
        host.parked_job = Some("job".to_owned());
    });
    rig.entry(S4, demo_project::DIR, |child| {
        child.background = true;
        child.job = Some("job".to_owned());
    });

    for name in ["x", S9, S3] {
        assert_eq!(refused(rig.remove(name)), not_found(), "{name}");
    }
    let number = rig.ask(OpName::SessionRemove, json!({"session": 1}));
    assert_eq!(refused(number), not_found());
    let unhide = rig.ask(OpName::SessionUnhide, json!({"session": "x"}));
    assert_eq!(refused(unhide), not_found());
    for name in ["x", "general"] {
        for op in [OpName::GroupRemove, OpName::GroupUnhide] {
            let answer = rig.ask(op, json!({"group": name}));
            assert_eq!(refused(answer), not_found(), "{name} {op:?}");
        }
    }
    assert_eq!(rig.writes(), 0);
    // The control: the child of that host is removed by its own id, and its row goes.
    assert!(rig.remove(S4).is_ok());
    assert_eq!(rig.shown(), []);
}

#[test]
fn neg_an_unreadable_index_is_unavailable_not_absent() {
    let rig = rig();
    rig.source.sources.lock().unwrap().transcripts_readable = false;
    let (_, gone) = demo_project::sibling("gone");

    let unavailable = (ErrorCode::Unavailable, None);
    assert_eq!(refused(rig.remove(S9)), unavailable);
    assert_eq!(refused(rig.remove_group(&gone)), unavailable);
    assert_eq!(rig.writes(), 0);

    rig.seed([(Target::Group(gone.clone()), DAY_MS)]);
    let again = rig.remove_group(&gone);

    let expected = json!({"hidden": true, "sessions": 0, "dropped": 0});
    assert_eq!(again, Ok(expected));
    assert_eq!(rig.stored().groups[&gone], rig.now(), "stamped again");
}

#[test]
fn neg_a_session_that_cannot_be_read_is_unavailable_and_nothing_is_written() {
    let rig = rig();
    rig.transcript(S1, demo_project::DIR, 1_000);
    rig.source.unreadable.lock().unwrap().insert(session(S1));

    assert_eq!(refused(rig.remove(S1)), (ErrorCode::Unavailable, None));
    assert_eq!(rig.writes(), 0);
}

#[test]
fn neg_a_cut_walk_is_no_absence_of_a_folder() {
    let rig = rig();
    let (folder, _) = demo_project::sibling("other");
    rig.transcript(S1, &folder, 60 * DAY_MS);
    rig.transcript(S2, &folder, 61 * DAY_MS);
    let (_, missing) = demo_project::sibling("missing");
    *rig.source.walk_max.lock().unwrap() = Some(1);

    let cut = rig.remove_group(&missing);
    assert_eq!(refused(cut), (ErrorCode::Unavailable, None));

    *rig.source.walk_max.lock().unwrap() = None;
    assert_eq!(refused(rig.remove_group(&missing)), not_found());
    assert_eq!(rig.writes(), 0);
}

#[test]
fn pos_a_folder_is_removed_with_its_count() {
    let rig = rig();
    let (folder, key) = demo_project::sibling("other");
    for name in [S1, S2, S3] {
        rig.transcript(name, &folder, 10_000);
    }
    // An agent of a project that is not listed: its row is in the folder and always shows.
    let unlisted = ProjectKey::parse("2222222222222222").unwrap();
    rig.entry(S4, &folder, |_| {});
    rig.agent(1, unlisted, S4);
    assert_eq!(rig.shown().len(), 4);

    let answer = rig.remove_group(&key);

    let expected = json!({"hidden": true, "sessions": 3, "dropped": 0});
    assert_eq!(answer, Ok(expected));
    assert_eq!(rig.shown(), [session(S4)]);

    rig.clock.advance(SOURCE_TTL);
    rig.transcript(S9, &folder, 0);
    assert_eq!(rig.shown(), [session(S4), session(S9)], "a new one shows");

    let back = rig.ask(OpName::GroupUnhide, json!({"group": key}));
    assert_eq!(back, Ok(json!({"hidden": false})));
    assert_eq!(rig.shown().len(), 5);
}

#[test]
fn pos_a_folder_whose_sessions_are_30_days_old_can_be_removed() {
    let rig = rig();
    rig.transcript(S1, OLD, 30 * DAY_MS);
    let key = project_key_for(Path::new(OLD)).unwrap();
    assert_eq!(rig.shown(), []);

    let answer = rig.remove_group(&key);

    let expected = json!({"hidden": true, "sessions": 1, "dropped": 0});
    assert_eq!(answer, Ok(expected));
    assert_eq!(rig.walks(), 1);
    let listed = rig.list();
    let group = &listed["groups"][0];
    assert_eq!(group["group"], json!(key));
    assert_eq!(group["name"], "old");
    assert_eq!(group["dir"], OLD_SHOWN);
    assert_eq!(rig.walks(), 2, "one walk for one request");
}

#[test]
fn neg_projects_general_and_the_unknown_folder() {
    let rig = rig();
    rig.transcript(S1, "relative", 10);

    let registered = rig.remove_group(&demo_project::key());
    assert_eq!(refused(registered), conflict("registered"));
    let general = rig.ask(OpName::GroupRemove, json!({"group": "general"}));
    assert_eq!(refused(general), not_found());
    let unknown = project_key_of_text("");
    assert_eq!(refused(rig.remove_group(&unknown)), not_found());
    rig.seed([(Target::Group(unknown.clone()), DAY_MS)]);
    assert_eq!(refused(rig.remove_group(&unknown)), not_found(), "stored");
    assert_eq!(rig.writes(), 0);
}

#[test]
fn neg_a_failed_write_is_internal_without_a_path() {
    let rig = rig();
    rig.transcript(S1, demo_project::DIR, 10);
    rig.file.fail_next.store(true, Ordering::SeqCst);

    let answer = rig.remove(S1);

    assert_eq!(refused(answer), (ErrorCode::Internal, None));
    assert_eq!(rig.shown(), [session(S1)]);
}

/// A rig whose list is the real store over a `hidden.json` that is a link to `target`.
fn linked_rig(temp: &TempDir, target: &Path, link: impl Fn(&Path, &Path)) -> Rig {
    let paths = Paths {
        config: temp.path().join("config"),
        state: temp.path().join("state"),
        run: temp.path().join("run"),
    };
    let _ = fs::create_dir(&paths.state);
    let _ = fs::remove_file(paths.hidden_file());
    link(target, &paths.hidden_file());
    let store = Arc::new(HiddenStore::new(&paths, current_owner().unwrap()));
    rig_over(store, Arc::new(FakeHiddenFile::default()))
}

#[test]
fn neg_a_linked_list_refuses_the_save_and_keeps_its_target() {
    type Link = fn(&Path, &Path);
    let temp = TempDir::new().unwrap();
    let target = temp.path().join("target.json");
    let kept = format!("{{\"v\":1,\"sessions\":{{\"{S2}\":{{\"at\":1}}}},\"groups\":{{}}}}");
    fs::write(&target, &kept).unwrap();
    let links: &[Link] = &[
        |to, at| fs::hard_link(to, at).unwrap(),
        #[cfg(unix)]
        |to, at| std::os::unix::fs::symlink(to, at).unwrap(),
    ];

    for link in links {
        let rig = linked_rig(&temp, &target, link);
        rig.transcript(S1, demo_project::DIR, 10);

        let error = rig.remove(S1).unwrap_err();

        assert_eq!(error.code, ErrorCode::Internal);
        let sent = serde_json::to_string(&error).unwrap();
        let name = temp.path().file_name().unwrap().to_str().unwrap();
        assert!(
            !sent.contains(name) && !sent.contains("hidden.json"),
            "{sent}"
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), kept);
        assert_eq!(rig.hidden.removed(), Removed::default());
        assert_eq!(rig.shown(), [session(S1)]);
    }
}

/// One request, made when asked.
type Ask<'a> = &'a dyn Fn() -> Result<Value, ErrorBody>;

#[test]
fn neg_no_write_while_the_list_cannot_be_read() {
    let rig = rig();
    rig.transcript(S1, demo_project::DIR, 10);
    let (folder, key) = demo_project::sibling("other");
    rig.transcript(S3, &folder, 10);
    // No session is in this one: only its entry names it.
    let (_, gone) = demo_project::sibling("gone");
    let (_, never) = demo_project::sibling("never");
    rig.seed([
        (Target::Session(session(S2)), 10),
        (Target::Group(gone.clone()), 10),
    ]);
    let old = rig.stored();
    let asks: [(&str, Ask<'_>); 6] = [
        ("a removal", &|| rig.remove(S1)),
        ("show again", &|| {
            rig.ask(OpName::SessionUnhide, json!({"session": S2}))
        }),
        ("show nothing", &|| {
            rig.ask(OpName::SessionUnhide, json!({"session": S9}))
        }),
        ("a folder", &|| rig.remove_group(&key)),
        ("a stored folder that is gone", &|| rig.remove_group(&gone)),
        ("a folder nika never saw", &|| rig.remove_group(&never)),
    ];

    for (what, ask) in asks {
        rig.file.fail_load.store(true, Ordering::SeqCst);
        let answer = ask();
        let unavailable = Err((ErrorCode::Unavailable, None));
        assert_eq!(
            answer.map_err(|error| (error.code, error.reason)),
            unavailable,
            "{what}"
        );
        assert_eq!(rig.writes(), 0, "{what}");
        assert_eq!(rig.stored(), old, "{what}");
    }
}

#[test]
fn neg_a_list_of_garbage_is_replaced_by_a_removal() {
    let rig = rig();
    rig.transcript(S1, demo_project::DIR, 10);
    rig.file.save(b"{").unwrap();

    assert_eq!(rig.remove(S1), Ok(json!({"hidden": true, "dropped": 0})));

    assert!(rig.stored().sessions.contains_key(&session(S1)));
}

/// A rig whose list is the real store, and the path of its `hidden.json`, which holds `content`.
fn stored_rig(temp: &TempDir, content: &str) -> (Rig, PathBuf) {
    let paths = Paths {
        config: temp.path().join("config"),
        state: temp.path().join("state"),
        run: temp.path().join("run"),
    };
    fs::create_dir(&paths.state).unwrap();
    let file = paths.hidden_file();
    fs::write(&file, content).unwrap();
    let store = Arc::new(HiddenStore::new(&paths, current_owner().unwrap()));
    (rig_over(store, Arc::new(FakeHiddenFile::default())), file)
}

/// A list that holds `S2`, removed at the time 1, padded with `spaces` spaces.
fn list_of_s2(spaces: usize) -> String {
    let doc = format!("{{\"v\":1,\"sessions\":{{\"{S2}\":{{\"at\":1}}}},\"groups\":{{}}}}");
    format!("{doc}{}", " ".repeat(spaces))
}

#[cfg(unix)]
#[test]
fn neg_a_list_of_mode_000_is_unavailable_and_keeps_its_bytes() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new().unwrap();
    let kept = list_of_s2(0);
    let (rig, file) = stored_rig(&temp, &kept);
    rig.transcript(S1, demo_project::DIR, 10);
    let mode = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o000);
    // Only root reads a file of mode 000; as root there is nothing to test, so the test ends.
    if fs::read(&file).is_ok() {
        return;
    }

    let answers = [
        rig.remove(S1),
        rig.ask(OpName::SessionUnhide, json!({"session": S2})),
        rig.remove_group(&demo_project::sibling("gone").1),
    ];
    mode(0o600);

    for answer in answers {
        assert_eq!(refused(answer), (ErrorCode::Unavailable, None));
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), kept);
}

#[test]
fn neg_a_list_over_the_read_limit_is_replaced_by_a_removal() {
    let temp = TempDir::new().unwrap();
    let (rig, file) = stored_rig(&temp, &list_of_s2(65_536));
    rig.transcript(S1, demo_project::DIR, 10);

    assert_eq!(rig.remove(S1), Ok(json!({"hidden": true, "dropped": 0})));

    let written = fs::read_to_string(&file).unwrap();
    assert!(
        written.contains(S1) && !written.contains(S2),
        "{}",
        written.len()
    );
}

#[test]
fn pos_show_again_writes_only_on_change() {
    let rig = rig();
    let (_, key) = demo_project::sibling("other");
    let unhide = |op, args| assert_eq!(rig.ask(op, args), Ok(json!({"hidden": false})));

    unhide(OpName::SessionUnhide, json!({"session": S9}));
    unhide(OpName::GroupUnhide, json!({"group": key}));
    assert_eq!(rig.writes(), 0);

    let old = Target::Session(session(S1));
    rig.seed([(old, 90 * DAY_MS + 1), (Target::Group(key.clone()), 10)]);
    unhide(OpName::SessionUnhide, json!({"session": S9}));
    assert_eq!(rig.writes(), 1);
    assert!(rig.stored().sessions.is_empty());
    assert!(rig.stored().groups.contains_key(&key));

    // A write takes out what a live agent makes pointless.
    rig.agent(1, demo_project::key(), S2);
    rig.seed([(Target::Session(session(S2)), 10)]);
    unhide(OpName::SessionUnhide, json!({"session": S9}));
    assert_eq!(rig.writes(), 1);
    assert!(rig.stored().sessions.is_empty());
}

#[test]
fn pos_the_list_is_newest_first_and_capped() {
    let rig = rig();
    let empty = json!({"sessions": [], "groups": [], "sessions_more": 0, "groups_more": 0});
    assert_eq!(rig.list(), empty);
    assert_eq!(rig.walks(), 0);

    let numbered = |n: u64| session(&format!("{n:08x}-1111-4111-8111-111111111111"));
    let key = |n: u64| ProjectKey::parse(&format!("{n:016x}")).unwrap();
    let sessions = (0..101).map(|n| (Target::Session(numbered(n)), 200 - n));
    let groups = (0..101).map(|n| (Target::Group(key(n)), 200 - n));
    rig.seed(sessions.chain(groups));

    let listed = rig.list();

    for part in ["sessions", "groups"] {
        assert_eq!(listed[part].as_array().unwrap().len(), 100, "{part}");
        assert_eq!(listed[format!("{part}_more")], 1, "{part}");
    }
    assert_eq!(listed["sessions"][0]["session"], json!(numbered(100)));
    assert_eq!(listed["sessions"][99]["session"], json!(numbered(1)));
    assert_eq!(listed["groups"][0]["group"], json!(key(100)));
    assert_eq!(listed["groups"][0]["at"], rig.now() - 100);
    assert_eq!(listed["groups"][0]["name"], Value::Null);
    assert_eq!(listed["groups"][0]["dir"], Value::Null);
    assert_eq!(listed["sessions"][0]["name"], Value::Null);
    assert_eq!(listed["sessions"][0]["project"], Value::Null);
}

#[test]
fn pos_the_texts_of_the_list_are_cleaned_and_cut() {
    let rig = rig();
    let long = format!("{}{}", demo_project::sibling("x").0, "y".repeat(400));
    rig.transcript(S1, &long, 10);
    rig.source.transcripts.lock().unwrap()[0].facts.custom_title =
        Some(format!("a\u{1b}[31m\u{7}{}", "b".repeat(200)));
    let key = project_key_for(Path::new(&long)).unwrap();
    rig.seed([(Target::Session(session(S1)), 10), (Target::Group(key), 10)]);

    let listed = rig.list();

    let text = |part: &str, field: &str| listed[part][0][field].as_str().unwrap().to_owned();
    assert_eq!(text("sessions", "name"), format!("a {}", "b".repeat(78)));
    assert_eq!(text("sessions", "project").chars().count(), 80);
    assert_eq!(text("groups", "name").chars().count(), 120);
    assert_eq!(text("groups", "dir").chars().count(), 300);
}

#[test]
fn pos_an_unreadable_index_leaves_names_unknown() {
    let rig = rig();
    rig.source.sources.lock().unwrap().transcripts_readable = false;
    let (folder, key) = demo_project::sibling("other");
    // Listed but unreadable: were it read, the session and its folder would have names.
    rig.transcript(S1, &folder, 1_000);
    rig.source.unreadable.lock().unwrap().insert(session(S1));
    rig.seed([
        (Target::Session(session(S1)), 10),
        (Target::Group(key.clone()), 10),
    ]);
    let at = rig.now() - 10;

    let listed = rig.list();

    let expected = json!({
        "sessions": [{"session": S1, "at": at, "name": null, "project": null}],
        "groups": [{"group": key, "at": at, "name": null, "dir": null}],
        "sessions_more": 0,
        "groups_more": 0,
    });
    assert_eq!(listed, expected);
    assert_eq!(rig.writes(), 0);
}

#[test]
fn neg_no_walk_when_every_folder_is_known() {
    let rig = rig();
    let (folder, key) = demo_project::sibling("other");
    rig.transcript(S1, &folder, 10);
    rig.seed([(Target::Group(demo_project::key()), 10)]);

    assert!(rig.remove_group(&key).is_ok());
    let listed = rig.list();

    assert_eq!(listed["groups"].as_array().unwrap().len(), 2);
    assert_eq!(rig.walks(), 0);
}

#[test]
fn neg_other_arguments_are_invalid() {
    let rig = rig();
    let (_, key) = demo_project::sibling("other");
    let wrong = [
        (OpName::HiddenList, json!({"x": 1})),
        (OpName::HiddenList, json!([])),
        (OpName::SessionRemove, json!({})),
        (OpName::SessionRemove, json!({"session": S1, "x": 1})),
        (OpName::SessionUnhide, json!([S1])),
        (OpName::GroupRemove, json!({"session": S1})),
        (OpName::GroupUnhide, json!({"group": key, "x": 1})),
    ];

    for (op, args) in wrong {
        let answer = rig.ask(op, args.clone());
        assert_eq!(refused(answer), (ErrorCode::Invalid, None), "{op:?} {args}");
    }
    assert_eq!(rig.writes(), 0);
}
