//! Tests of `Sessions::start` and the exit road, with ports of their own: a PTY that records what
//! it was asked and what the table held at that moment, a minter with fixed bytes, an observer
//! and a log that keep what they were told. Ids and tokens are synthetic values made at run time.

use std::ffi::OsString;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use nika_kernel::error::ConflictReason;
use nika_kernel::ids::{AgentToken, Brief, HookToken, ModelId, SessionId};
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::AgentStatus;

use super::start::StartPorts;
use super::*;
use crate::features::sessions::domain::runtime::{
    AgentRuntime, ExitObserver, HookTarget, LaunchPlan, LaunchSpec, LaunchSpecBuilder,
    LaunchSpecError, RawHook,
};
use crate::features::sessions::domain::start::{
    AGENT_TOKEN_ENV, HOOK_TOKEN_ENV, MintError, Minter, OnExit, PtySpawn, SpawnError, Spawned,
    StartError, Started,
};
use crate::features::sessions::domain::status::StatusReason;
use crate::features::sessions::domain::terminal::TerminalSink;
use crate::features::sessions::domain::terminal::fake::FakeScreens;
use crate::shared::clock::{Clock, FakeClock};

const PROJECT: &str = "2222222222222222";

/// An absolute path on this OS.
fn abs(name: &str) -> PathBuf {
    let root = if cfg!(windows) {
        r"C:\start-test"
    } else {
        "/start-test"
    };
    PathBuf::from(root).join(name)
}

/// A runtime that puts the brief alone in the argv and the spec's env in the plan.
struct Echo;

impl AgentRuntime for Echo {
    fn launch(&self, spec: &LaunchSpec) -> LaunchPlan {
        LaunchPlan {
            program: spec.claude.clone(),
            args: vec![
                OsString::from("--session-id"),
                OsString::from(spec.session.as_str()),
                OsString::from("--"),
                OsString::from(spec.brief.as_str()),
            ],
            env: spec.env.clone(),
            cwd: spec.cwd.clone(),
        }
    }

    fn map_hook(&self, _: &RawHook) -> Option<AgentEvent> {
        None
    }
}

/// What the table held when the PTY was asked to spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    rows: Vec<(AgentStatus, String)>,
    roots: usize,
}

/// A PTY port that notes the plan and the table at the moment of the call, answers `result` and
/// keeps the exit callback so that a test ends the agent when it likes.
struct FakePty {
    table: Mutex<Option<Arc<Sessions>>>,
    result: Mutex<Result<Spawned, SpawnError>>,
    plans: Mutex<Vec<LaunchPlan>>,
    seen: Mutex<Vec<Seen>>,
    on_exit: Mutex<Option<OnExit>>,
    /// Whether the exit callback runs inside `spawn`, before it returns: an agent that ends at once.
    exits_inside: Mutex<Option<i32>>,
}

impl FakePty {
    fn answering(result: Result<Spawned, SpawnError>) -> Arc<Self> {
        Arc::new(Self {
            table: Mutex::new(None),
            result: Mutex::new(result),
            plans: Mutex::default(),
            seen: Mutex::default(),
            on_exit: Mutex::default(),
            exits_inside: Mutex::default(),
        })
    }

    fn spawning(pid: u32, start: Option<ProcStart>) -> Arc<Self> {
        Self::answering(Ok(Spawned { pid, start }))
    }

    fn watching(&self, table: &Arc<Sessions>) {
        *self.table.lock().unwrap() = Some(Arc::clone(table));
    }

    fn exit_with(&self, code: Option<i32>) {
        let on_exit = self.on_exit.lock().unwrap().take().unwrap();
        on_exit(code);
    }
}

impl PtySpawn for FakePty {
    fn spawn(
        &self,
        plan: &LaunchPlan,
        _: AgentId,
        _: Arc<dyn TerminalSink>,
        on_exit: OnExit,
    ) -> Result<Spawned, SpawnError> {
        self.plans.lock().unwrap().push(plan.clone());
        if let Some(table) = self.table.lock().unwrap().as_ref() {
            let rows = table
                .rows(&Caller::User)
                .into_iter()
                .map(|row| (row.status, row.reason))
                .collect();
            let roots = table.roots().len();
            self.seen.lock().unwrap().push(Seen { rows, roots });
        }
        if let Some(code) = *self.exits_inside.lock().unwrap() {
            on_exit(Some(code));
        } else {
            *self.on_exit.lock().unwrap() = Some(on_exit);
        }
        *self.result.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A minter that gives fixed bytes, or fails at the step named in `fail`.
struct FixedMinter {
    fail: Option<&'static str>,
}

impl FixedMinter {
    fn step(&self, what: &'static str) -> Result<(), MintError> {
        if self.fail == Some(what) {
            Err(MintError)
        } else {
            Ok(())
        }
    }
}

impl Minter for FixedMinter {
    fn agent_id(&self) -> Result<AgentId, MintError> {
        self.step("agent_id")?;
        Ok(AgentId::from_bytes([0x11; 8]))
    }

    fn session_id(&self) -> Result<SessionId, MintError> {
        self.step("session_id")?;
        Ok(SessionId::from_random([0x33; 16]))
    }

    fn agent_token(&self) -> Result<AgentToken, MintError> {
        self.step("agent_token")?;
        Ok(AgentToken::from_bytes([0x44; 32]))
    }

    fn hook_token(&self) -> Result<HookToken, MintError> {
        self.step("hook_token")?;
        Ok(HookToken::from_bytes([0x55; 32]))
    }
}

/// An observer and a log that write what they hear to one list, in order, and what the table
/// said at the moment each exit was told.
#[derive(Default)]
struct Events {
    lines: Mutex<Vec<String>>,
    at_exit: Mutex<Vec<AtExit>>,
}

/// What the table says when the observer is told an agent has ended: the end is applied and the
/// tokens are taken back before anyone hears of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AtExit {
    row: (AgentStatus, String),
    /// Whether the table had taken the tokens back with `revoke`: an ended agent's tokens do not
    /// work either way, so the two lookups below cannot tell.
    revoked: bool,
    hook_token_found: bool,
    agent_token_found: bool,
    roots: usize,
}

impl Events {
    fn push(&self, text: String) {
        self.lines.lock().unwrap().push(text);
    }

    fn all(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    fn at_exit(&self) -> Vec<AtExit> {
        self.at_exit.lock().unwrap().clone()
    }
}

/// Writes that it was told, and reads the table at that moment (not afterwards, when every order
/// of the steps would look the same).
struct Observer {
    events: Arc<Events>,
    sessions: Arc<Sessions>,
}

impl ExitObserver for Observer {
    fn exited(&self, id: &AgentId) {
        self.events.push(format!("exited {}", id.as_str()));
        let row = self
            .sessions
            .rows(&Caller::User)
            .into_iter()
            .find(|row| row.id == *id)
            .map(|row| (row.status, row.reason))
            .unwrap();
        self.events.at_exit.lock().unwrap().push(AtExit {
            row,
            revoked: self.sessions.is_revoked(id),
            hook_token_found: self
                .sessions
                .by_hook_token(HookToken::from_bytes([0x55; 32]).as_str())
                .is_some(),
            agent_token_found: self
                .sessions
                .by_token(AgentToken::from_bytes([0x44; 32]).as_str())
                .is_some(),
            roots: self.sessions.roots().len(),
        });
    }
}

/// The table, the ports, and the handles a test looks at.
struct Rig {
    sessions: Arc<Sessions>,
    pty: Arc<FakePty>,
    events: Arc<Events>,
    ports: StartPorts,
    clock: Arc<FakeClock>,
}

impl Rig {
    fn with(pty: Arc<FakePty>, minter: FixedMinter) -> Self {
        let sessions = Arc::new(Sessions::new());
        pty.watching(&sessions);
        let events = Arc::new(Events::default());
        let clock = Arc::new(FakeClock::new());
        let logged = Arc::clone(&events);
        let ports = StartPorts {
            runtime: Arc::new(Echo),
            pty: Arc::clone(&pty) as Arc<dyn PtySpawn>,
            screens: Arc::new(FakeScreens),
            minter: Arc::new(minter),
            exit: Arc::new(Observer {
                events: Arc::clone(&events),
                sessions: Arc::clone(&sessions),
            }),
            log: Arc::new(move |event| logged.push(format!("log {event}"))),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
        };
        Self {
            sessions,
            pty,
            events,
            ports,
            clock,
        }
    }

    fn working() -> Self {
        Self::with(
            FakePty::spawning(4242, Some(ProcStart(77))),
            FixedMinter { fail: None },
        )
    }

    fn start(&self, name: &str) -> Result<Started, StartError> {
        self.sessions.start(
            &self.ports,
            builder(),
            ProjectKey::parse(PROJECT).unwrap(),
            AgentName::parse(name).unwrap(),
        )
    }

    fn row(&self) -> (AgentStatus, String) {
        let rows = self.sessions.rows(&Caller::User);
        let row = rows.into_iter().next().unwrap();
        (row.status, row.reason)
    }
}

/// What the spawner hands over: everything but the session and the tokens.
fn builder() -> LaunchSpecBuilder {
    LaunchSpec::builder()
        .claude(abs("claude"))
        .cwd(abs("project"))
        .model(ModelId::parse("claude-haiku-5-5").unwrap())
        .brief(Brief::parse("say hello").unwrap())
        .hooks(HookTarget::Http { port: 1111 })
        .env(vec![(OsString::from("PATH"), OsString::from("/bin"))])
}

#[test]
fn pos_start_gives_the_id_and_session_and_lists_the_agent_working() {
    let rig = Rig::working();

    let started = rig.start("demo").unwrap();

    assert_eq!(started.id, AgentId::from_bytes([0x11; 8]));
    assert_eq!(started.session, SessionId::from_random([0x33; 16]));
    assert_eq!(rig.row(), (AgentStatus::Working, "start".to_owned()));
    assert_eq!(rig.sessions.agent_count(), 1);
}

#[test]
fn pos_the_record_is_in_the_table_before_the_spawn_and_has_no_process_yet() {
    let rig = Rig::working();

    rig.start("demo").unwrap();

    // What the PTY port saw at the moment it was asked: Working with `start`, no root yet.
    let seen = rig.pty.seen.lock().unwrap().clone();
    let working = (AgentStatus::Working, "start".to_owned());
    assert_eq!(
        seen,
        [Seen {
            rows: vec![working],
            roots: 0
        }]
    );
}

#[test]
fn pos_a_spawned_agent_is_a_root_with_the_pid_and_start_the_pty_gave() {
    let rig = Rig::working();

    let started = rig.start("demo").unwrap();

    let roots = rig.sessions.roots();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].id, started.id);
    assert_eq!(roots[0].pid, 4242);
    assert_eq!(roots[0].start, ProcStart(77));
}

#[test]
fn neg_a_child_that_ended_before_its_start_was_read_is_never_a_root() {
    let rig = Rig::with(FakePty::spawning(4242, None), FixedMinter { fail: None });

    rig.start("demo").unwrap();

    assert_eq!(rig.sessions.roots(), Vec::new());
    assert_eq!(rig.row(), (AgentStatus::Working, "start".to_owned()));
}

#[test]
fn pos_the_plan_carries_the_session_in_argv_and_both_tokens_only_in_the_env() {
    let rig = Rig::working();

    let started = rig.start("demo").unwrap();

    let plans = rig.pty.plans.lock().unwrap().clone();
    let plan = &plans[0];
    let agent = AgentToken::from_bytes([0x44; 32]);
    let hook = HookToken::from_bytes([0x55; 32]);
    let env = |name: &str| {
        plan.env
            .iter()
            .find(|(have, _)| have == name)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(env(AGENT_TOKEN_ENV), Some(OsString::from(agent.as_str())));
    assert_eq!(env(HOOK_TOKEN_ENV), Some(OsString::from(hook.as_str())));
    assert_eq!(
        env("PATH"),
        Some(OsString::from("/bin")),
        "the base env stays"
    );
    assert!(
        plan.args
            .contains(&OsString::from(started.session.as_str()))
    );
    for arg in &plan.args {
        let text = arg.to_string_lossy();
        assert!(!text.contains(agent.as_str()), "agent token in argv");
        assert!(!text.contains(hook.as_str()), "hook token in argv");
    }
}

#[test]
fn neg_a_live_name_of_the_project_is_name_taken_and_spawns_nothing() {
    let rig = Rig::working();
    rig.start("demo").unwrap();

    let second = rig.start("demo");

    assert!(matches!(second, Err(StartError::NameTaken)), "{second:?}");
    assert_eq!(rig.pty.plans.lock().unwrap().len(), 1, "no second spawn");
    assert_eq!(rig.sessions.rows(&Caller::User).len(), 1);
}

#[test]
fn neg_name_taken_maps_to_the_conflict_reason_of_the_wire() {
    assert_eq!(ConflictReason::NameTaken.as_str(), "name-taken");
}

#[test]
fn neg_a_spec_that_cannot_be_built_is_a_spec_error_and_leaves_no_record() {
    let rig = Rig::working();
    let incomplete = LaunchSpec::builder().claude(abs("claude"));

    let result = rig.sessions.start(
        &rig.ports,
        incomplete,
        ProjectKey::parse(PROJECT).unwrap(),
        AgentName::parse("demo").unwrap(),
    );

    assert!(
        matches!(
            result,
            Err(StartError::Spec(LaunchSpecError::Missing("cwd")))
        ),
        "{result:?}"
    );
    assert_eq!(rig.sessions.rows(&Caller::User), Vec::new());
    assert_eq!(rig.pty.plans.lock().unwrap().len(), 0);
}

#[test]
fn neg_a_minter_that_fails_at_any_step_starts_nothing() {
    for step in ["agent_id", "session_id", "agent_token", "hook_token"] {
        let rig = Rig::with(
            FakePty::spawning(1, Some(ProcStart(1))),
            FixedMinter { fail: Some(step) },
        );

        let result = rig.start("demo");

        assert!(
            matches!(result, Err(StartError::Mint)),
            "{step}: {result:?}"
        );
        assert_eq!(rig.sessions.rows(&Caller::User), Vec::new(), "{step}");
        assert_eq!(rig.pty.plans.lock().unwrap().len(), 0, "{step}");
    }
}

#[test]
fn neg_a_failed_spawn_leaves_the_record_failed_with_spawn_error_and_tokens_taken_back() {
    let rig = Rig::with(
        FakePty::answering(Err(SpawnError)),
        FixedMinter { fail: None },
    );

    let result = rig.start("demo");

    assert!(matches!(result, Err(StartError::Spawn)), "{result:?}");
    assert_eq!(rig.row(), (AgentStatus::Failed, "spawn-error".to_owned()));
    let agent = AgentToken::from_bytes([0x44; 32]);
    let hook = HookToken::from_bytes([0x55; 32]);
    assert_eq!(rig.sessions.by_hook_token(hook.as_str()), None);
    assert_eq!(rig.sessions.by_token(agent.as_str()), None);
    assert_eq!(rig.sessions.agent_count(), 0);
    // The observer is told, so a hold of the agent would be let go, and the log shows the end.
    let id = AgentId::from_bytes([0x11; 8]);
    assert_eq!(
        rig.events.all(),
        [
            format!(
                "log agent_started id={} project={PROJECT} name=demo model=claude-haiku-5-5",
                id.as_str()
            ),
            format!("exited {}", id.as_str()),
            format!("log agent_ended id={} code=none", id.as_str()),
        ]
    );
    // It is told of the failed start with the failure applied and the tokens taken back.
    assert_eq!(
        rig.events.at_exit(),
        [AtExit {
            row: (AgentStatus::Failed, "spawn-error".to_owned()),
            revoked: true,
            hook_token_found: false,
            agent_token_found: false,
            roots: 0,
        }]
    );
}

#[test]
fn pos_the_name_of_an_agent_whose_start_failed_is_free_for_insert() {
    let rig = Rig::with(
        FakePty::answering(Err(SpawnError)),
        FixedMinter { fail: None },
    );
    assert!(rig.start("demo").is_err());

    // The same fixed minter makes the same id, which the table knows: a real minter does not.
    let second = rig.sessions.insert(AgentRecord {
        id: AgentId::from_bytes([0x22; 8]),
        project: ProjectKey::parse(PROJECT).unwrap(),
        name: AgentName::parse("demo").unwrap(),
        model: ModelId::parse("claude-haiku-5-5").unwrap(),
        role: AgentRole::Agent,
        session: SessionId::from_random([0x66; 16]),
        process: None,
        agent_token: AgentToken::from_bytes([0x77; 32]),
        hook_token: HookToken::from_bytes([0x78; 32]),
        state: AgentState::started(1),
    });
    assert_eq!(second, Ok(()));
}

#[test]
fn pos_the_exit_road_applies_the_exit_revokes_tells_the_observer_and_logs_in_that_order() {
    let rig = Rig::working();
    let started = rig.start("demo").unwrap();
    let id = started.id.clone();
    let hook = HookToken::from_bytes([0x55; 32]);
    assert_eq!(rig.sessions.by_hook_token(hook.as_str()), Some(id.clone()));

    rig.clock.advance(std::time::Duration::from_secs(5));
    rig.pty.exit_with(Some(0));

    assert_eq!(rig.row(), (AgentStatus::Ended, "exit:0".to_owned()));
    assert_eq!(rig.sessions.by_hook_token(hook.as_str()), None, "revoked");
    assert_eq!(rig.sessions.roots(), Vec::new());
    let events = rig.events.all();
    assert_eq!(
        events[1..],
        [
            format!("exited {}", id.as_str()),
            format!("log agent_ended id={} code=0", id.as_str()),
        ]
    );
    // The observer found the end applied and both tokens taken back already: it is told third.
    assert_eq!(
        rig.events.at_exit(),
        [AtExit {
            row: (AgentStatus::Ended, "exit:0".to_owned()),
            revoked: true,
            hook_token_found: false,
            agent_token_found: false,
            roots: 0,
        }]
    );
}

#[test]
fn pos_a_nonzero_exit_is_failed_with_the_code() {
    let rig = Rig::working();
    rig.start("demo").unwrap();

    rig.pty.exit_with(Some(3));

    assert_eq!(rig.row(), (AgentStatus::Failed, "exit:3".to_owned()));
}

#[test]
fn pos_an_exit_by_a_signal_is_failed_with_exit_signal() {
    let rig = Rig::working();
    rig.start("demo").unwrap();

    rig.pty.exit_with(None);

    let (status, reason) = rig.row();
    assert_eq!(
        (status, reason.as_str()),
        (AgentStatus::Failed, "exit:signal")
    );
}

#[test]
fn neg_an_exit_that_comes_before_the_process_is_noted_still_ends_the_record() {
    let pty = FakePty::spawning(4242, Some(ProcStart(77)));
    *pty.exits_inside.lock().unwrap() = Some(3);
    let rig = Rig::with(pty, FixedMinter { fail: None });

    let started = rig.start("demo");

    assert!(started.is_ok(), "{started:?}");
    assert_eq!(rig.row(), (AgentStatus::Failed, "exit:3".to_owned()));
    // The process is noted after the exit, on a record that ended: it is no root.
    assert_eq!(rig.sessions.roots(), Vec::new());
    let hook = HookToken::from_bytes([0x55; 32]);
    assert_eq!(rig.sessions.by_hook_token(hook.as_str()), None);
}

#[test]
fn neg_the_exit_road_changes_nothing_of_an_agent_that_already_ended() {
    let rig = Rig::working();
    let started = rig.start("demo").unwrap();
    rig.pty.exit_with(Some(0));
    let before = rig.sessions.rows(&Caller::User);

    // A second exit event of the same agent leaves the state final.
    let state = rig
        .sessions
        .apply(&started.id, AgentEvent::Exited { code: Some(9) }, None, 99);

    assert_eq!(state.map(|s| s.reason), Some(StatusReason::Exit(Some(0))));
    assert_eq!(rig.sessions.rows(&Caller::User), before);
}

#[test]
fn pos_the_status_time_is_the_clocks_wall_time() {
    let rig = Rig::working();
    rig.start("demo").unwrap();

    let since = rig.sessions.rows(&Caller::User)[0].since;

    assert_eq!(since, rig.clock.unix_ms());
}

/// An observer that panics when it is told of an end.
struct Panics;

impl ExitObserver for Panics {
    fn exited(&self, _: &AgentId) {
        panic!("the observer");
    }
}

#[test]
fn neg_an_exit_road_that_panics_still_drops_the_terminal() {
    let mut rig = Rig::working();
    rig.ports.exit = Arc::new(Panics);
    let started = rig.start("worker").unwrap();
    assert!(rig.sessions.terminal(&started.id).is_some());

    let told = catch_unwind(AssertUnwindSafe(|| rig.pty.exit_with(Some(0))));

    assert!(told.is_err());
    assert!(rig.sessions.terminal(&started.id).is_none());
}
