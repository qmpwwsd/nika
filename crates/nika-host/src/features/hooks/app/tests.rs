//! Tests of the hook router, with a real agent table, a runtime of its own, a clock that stands
//! still and a log that keeps its lines in memory. A call is answered by the time `deliver`
//! returns, so a test reads the answer with `try_recv` and never waits for a thread.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use nika_kernel::ids::{AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};
use nika_kernel::proto::{AgentRow, AgentStatus};
use serde_json::json;

use super::*;
use crate::features::hooks::domain::HOLD_TIMEOUT;
use crate::features::sessions::{
    AgentEvent, AgentRecord, AgentRole, AgentState, Caller, LaunchPlan, LaunchSpec,
};
use crate::shared::clock::FakeClock;

/// A runtime that maps the seven events of an agent's life and ignores every other one.
struct FakeRuntime;

impl AgentRuntime for FakeRuntime {
    fn launch(&self, spec: &LaunchSpec) -> LaunchPlan {
        LaunchPlan {
            program: spec.claude.clone(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: spec.cwd.clone(),
        }
    }

    fn map_hook(&self, ev: &RawHook) -> Option<AgentEvent> {
        match ev.event {
            "UserPromptSubmit" => Some(AgentEvent::PromptSubmitted),
            "PreToolUse" => Some(AgentEvent::ToolStarted),
            "Stop" => Some(AgentEvent::Stopped { background: false }),
            "SessionEnd" => Some(AgentEvent::SessionEnded),
            "PermissionRequest" => Some(AgentEvent::PermissionAsked),
            _ => None,
        }
    }
}

fn id(n: u8) -> AgentId {
    AgentId::from_bytes([n; 8])
}

/// The router with its table, clock and log, all of one test's own.
struct Rig {
    router: Arc<HookRouter>,
    sessions: Arc<Sessions>,
    clock: Arc<FakeClock>,
    /// The text of each event the router logged, as the log writes it after the time.
    events: Arc<Mutex<Vec<String>>>,
    /// Each refusal the router reported to its refusals sink, as `(status, reason)`.
    refusals: Arc<Mutex<Vec<(u16, &'static str)>>>,
}

fn rig() -> Rig {
    let sessions = Arc::new(Sessions::new());
    let clock = Arc::new(FakeClock::new());
    let events: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&events);
    let log: HookLog = Arc::new(move |event| {
        let mut lines = seen.lock().unwrap_or_else(PoisonError::into_inner);
        lines.push(event.to_string());
    });
    let refusals: Arc<Mutex<Vec<(u16, &'static str)>>> = Arc::default();
    let refused = Arc::clone(&refusals);
    let sink: HookRefusals = Arc::new(move |status, reason| {
        let mut all = refused.lock().unwrap_or_else(PoisonError::into_inner);
        all.push((status, reason));
    });
    let router = Arc::new(HookRouter::new(
        Arc::clone(&sessions) as _,
        Arc::new(FakeRuntime),
        Arc::clone(&clock) as Arc<dyn Clock>,
        log,
        sink,
        HOLD_TIMEOUT,
    ));
    Rig {
        router,
        sessions,
        clock,
        events,
        refusals,
    }
}

impl Rig {
    /// Starts agent `n`: working, from the clock's time now.
    fn add_agent(&self, n: u8) {
        let record = AgentRecord {
            id: id(n),
            project: ProjectKey::parse("2222222222222222").unwrap(),
            name: AgentName::parse(&format!("agent-{n}")).unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            role: AgentRole::Agent,
            session: SessionId::from_random([n; 16]),
            process: None,
            agent_token: AgentToken::from_bytes([n; 32]),
            hook_token: HookToken::from_bytes([n.wrapping_add(0x80); 32]),
            state: AgentState::started(self.clock.unix_ms()),
        };
        self.sessions.insert(record).unwrap();
    }

    /// Delivers a hook of agent `n` and gives the end where its answer comes.
    fn deliver(&self, n: u8, event: &'static str) -> Receiver<HookReply> {
        let (reply, answer) = mpsc::channel();
        let body = json!({"hook_event_name": event});
        self.router.deliver(HookCall {
            agent: id(n),
            event,
            body,
            reply,
        });
        answer
    }

    /// Agent `n` as `status` lists it.
    fn row(&self, n: u8) -> AgentRow {
        let rows = self.sessions.rows(&Caller::User);
        rows.into_iter().find(|row| row.id == id(n)).unwrap()
    }

    /// How many calls the router keeps open.
    fn held(&self) -> usize {
        self.router.holds().len()
    }

    /// The events logged so far, oldest first; a test sorts them when the order is not the point.
    fn log_lines(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The refusals the router has reported so far, oldest first.
    fn refused(&self) -> Vec<(u16, &'static str)> {
        self.refusals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn released(n: u8, why: &str) -> String {
    format!("hold_released agent={} why={why}", id(n).as_str())
}

#[test]
fn pos_user_prompt_submit_sets_working_and_replies_empty_at_once() {
    let rig = rig();
    rig.add_agent(1);
    rig.clock.advance(Duration::from_secs(1));
    rig.deliver(1, "Stop");
    assert_eq!(rig.row(1).status, AgentStatus::Waiting);
    rig.clock.advance(Duration::from_secs(4));

    let answer = rig.deliver(1, "UserPromptSubmit");

    assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
    let row = rig.row(1);
    assert_eq!(row.status, AgentStatus::Working);
    assert_eq!(row.reason, "hook:UserPromptSubmit");
    assert_eq!(row.since, rig.clock.unix_ms());
    assert_eq!(rig.held(), 0);
}

#[test]
fn pos_stop_sets_waiting() {
    let rig = rig();
    rig.add_agent(1);
    rig.clock.advance(Duration::from_secs(3));

    let answer = rig.deliver(1, "Stop");

    assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
    let row = rig.row(1);
    assert_eq!(row.status, AgentStatus::Waiting);
    assert_eq!(row.reason, "hook:Stop");
    assert_eq!(row.since, rig.clock.unix_ms());
    assert_eq!(rig.held(), 0);
}

#[test]
fn pos_pre_and_post_tool_use_are_always_answered_empty() {
    let rig = rig();
    rig.add_agent(1);
    rig.deliver(1, "Stop");

    // `PreToolUse` moves the agent; `PostToolUse` means nothing to the runtime.
    let pre = rig.deliver(1, "PreToolUse");
    assert_eq!(pre.try_recv(), Ok(HookReply::Empty));
    assert_eq!(rig.row(1).status, AgentStatus::Working);
    let post = rig.deliver(1, "PostToolUse");
    assert_eq!(post.try_recv(), Ok(HookReply::Empty));
    assert_eq!(rig.row(1).reason, "hook:PreToolUse");
    assert_eq!(rig.held(), 0);
    assert_eq!(rig.log_lines(), Vec::<String>::new());
}

#[test]
fn pos_permission_request_is_held() {
    let rig = rig();
    rig.add_agent(1);

    let answer = rig.deliver(1, "PermissionRequest");

    assert_eq!(
        answer.recv_timeout(Duration::from_millis(50)),
        Err(RecvTimeoutError::Timeout)
    );
    assert_eq!(rig.held(), 1);
    // E1 gives a permission request no status of its own.
    assert_eq!(rig.row(1).status, AgentStatus::Working);
    assert_eq!(rig.row(1).reason, "start");
    assert_eq!(rig.log_lines(), Vec::<String>::new());
}

#[test]
fn pos_holds_of_different_agents_are_kept_apart() {
    let rig = rig();
    rig.add_agent(1);
    rig.add_agent(2);

    let one = rig.deliver(1, "PermissionRequest");
    let two = rig.deliver(2, "PermissionRequest");
    assert_eq!(rig.held(), 2);

    rig.router.release_agent(&id(2));
    assert_eq!(two.try_recv(), Ok(HookReply::Empty));
    assert_eq!(one.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(rig.held(), 1);
}

#[test]
fn neg_s7_second_hold_of_one_agent_is_answered_at_once() {
    let rig = rig();
    rig.add_agent(1);
    let first = rig.deliver(1, "PermissionRequest");

    let second = rig.deliver(1, "PermissionRequest");

    assert_eq!(second.try_recv(), Ok(HookReply::Refused("second-hold")));
    assert_eq!(first.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(rig.held(), 1);
    // The refusal goes to the host's one throttled sink, not straight to the log.
    assert_eq!(rig.refused(), [(409, "second-hold")]);
    assert_eq!(rig.log_lines(), Vec::<String>::new());
    // The first is the one that stays held, and a release still answers it.
    rig.router.release_agent(&id(1));
    assert_eq!(first.try_recv(), Ok(HookReply::Empty));
}

#[test]
fn pos_hold_is_released_empty_after_600_s() {
    let rig = rig();
    rig.add_agent(1);
    let answer = rig.deliver(1, "PermissionRequest");
    assert_eq!(HOLD_TIMEOUT, Duration::from_secs(600));

    rig.clock.advance(Duration::from_secs(600));
    rig.router.tick();

    assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
    assert_eq!(rig.held(), 0);
    assert_eq!(rig.log_lines(), [released(1, "timeout")]);
    // The agent may ask again, and that call is held afresh.
    let again = rig.deliver(1, "PermissionRequest");
    assert_eq!(again.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(rig.held(), 1);
}

#[test]
fn neg_hold_is_kept_until_600_s_have_passed_and_ages_are_per_hold() {
    let rig = rig();
    rig.add_agent(1);
    rig.add_agent(2);
    let old = rig.deliver(1, "PermissionRequest");
    rig.clock.advance(Duration::from_secs(300));
    let young = rig.deliver(2, "PermissionRequest");

    rig.clock.advance(Duration::from_secs(299));
    rig.router.tick();
    assert_eq!(old.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(young.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(rig.log_lines(), Vec::<String>::new());

    // The first is 600 s old now, the second 300 s.
    rig.clock.advance(Duration::from_secs(1));
    rig.router.tick();
    assert_eq!(old.try_recv(), Ok(HookReply::Empty));
    assert_eq!(young.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(rig.held(), 1);
    assert_eq!(rig.log_lines(), [released(1, "timeout")]);
}

#[test]
fn pos_hold_is_released_empty_when_the_agent_exits() {
    let rig = rig();
    rig.add_agent(1);
    let answer = rig.deliver(1, "PermissionRequest");

    // Task 6's exit road holds the router as the observer of exits.
    let observer: &dyn ExitObserver = rig.router.as_ref();
    observer.exited(&id(1));

    assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
    assert_eq!(rig.held(), 0);
    assert_eq!(rig.log_lines(), [released(1, "agent-exit")]);
}

#[test]
fn neg_the_exit_of_another_agent_or_of_one_with_no_hold_releases_and_logs_nothing() {
    let rig = rig();
    rig.add_agent(1);
    rig.add_agent(2);
    let answer = rig.deliver(1, "PermissionRequest");

    rig.router.release_agent(&id(2));
    rig.router.release_agent(&id(9));

    assert_eq!(answer.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(rig.held(), 1);
    assert_eq!(rig.log_lines(), Vec::<String>::new());
}

#[test]
fn pos_release_all_answers_every_hold() {
    let rig = rig();
    let answers: Vec<_> = (1..=3)
        .map(|n| {
            rig.add_agent(n);
            rig.deliver(n, "PermissionRequest")
        })
        .collect();
    assert_eq!(rig.held(), 3);

    rig.router.release_all();

    for answer in &answers {
        assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
    }
    assert_eq!(rig.held(), 0);
    let mut lines = rig.log_lines();
    lines.sort();
    assert_eq!(
        lines,
        [
            released(1, "host-exit"),
            released(2, "host-exit"),
            released(3, "host-exit")
        ]
    );
}

#[test]
fn neg_s7_a_permission_request_after_release_all_is_answered_empty_and_not_held() {
    let rig = rig();
    rig.add_agent(1);
    rig.router.release_all();

    // The host is leaving: a late request is let go at once, so nothing waits on a dead process.
    let late = rig.deliver(1, "PermissionRequest");

    assert_eq!(late.try_recv(), Ok(HookReply::Empty));
    assert_eq!(rig.held(), 0);
    assert_eq!(rig.log_lines(), Vec::<String>::new());
    assert_eq!(rig.refused(), []);
}

#[test]
fn pos_a_closed_router_still_applies_the_hooks_that_are_not_held() {
    let rig = rig();
    rig.add_agent(1);
    rig.clock.advance(Duration::from_secs(1));
    rig.router.release_all();

    let answer = rig.deliver(1, "Stop");

    assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
    assert_eq!(rig.row(1).status, AgentStatus::Waiting);
}

#[test]
fn pos_release_all_twice_releases_each_hold_once() {
    let rig = rig();
    rig.add_agent(1);
    let held = rig.deliver(1, "PermissionRequest");

    rig.router.release_all();
    rig.router.release_all();

    assert_eq!(held.try_recv(), Ok(HookReply::Empty));
    assert_eq!(rig.log_lines(), [released(1, "host-exit")]);
}

#[test]
fn neg_release_all_with_nothing_held_logs_nothing() {
    let rig = rig();
    rig.add_agent(1);
    rig.deliver(1, "Stop");

    rig.router.release_all();

    assert_eq!(rig.log_lines(), Vec::<String>::new());
}

#[test]
fn neg_hook_for_an_ended_agent_changes_nothing() {
    let rig = rig();
    rig.add_agent(1);
    rig.clock.advance(Duration::from_secs(1));
    rig.sessions.apply(
        &id(1),
        AgentEvent::Exited { code: Some(0) },
        None,
        rig.clock.unix_ms(),
    );
    let ended = rig.row(1);
    assert_eq!(ended.status, AgentStatus::Ended);
    rig.clock.advance(Duration::from_secs(1));

    // A late `Stop`, `PreToolUse`, `SessionEnd` and permission request of a process that has gone.
    for event in ["Stop", "PreToolUse", "SessionEnd", "PermissionRequest"] {
        let answer = rig.deliver(1, event);
        assert_eq!(answer.try_recv(), Ok(HookReply::Empty), "{event}");
    }

    assert_eq!(rig.row(1), ended);
    assert_eq!(rig.held(), 0);
    assert_eq!(rig.log_lines(), Vec::<String>::new());
}

#[test]
fn neg_hook_for_an_unknown_agent_is_answered_empty_and_changes_nothing() {
    let rig = rig();
    rig.add_agent(1);
    let before = rig.row(1);

    for event in ["Stop", "PermissionRequest"] {
        let answer = rig.deliver(9, event);
        assert_eq!(answer.try_recv(), Ok(HookReply::Empty), "{event}");
    }

    assert_eq!(rig.row(1), before);
    assert_eq!(rig.held(), 0);
}

#[test]
fn neg_a_transport_that_went_away_does_not_stop_a_delivery_or_a_release() {
    let rig = rig();
    rig.add_agent(1);
    rig.add_agent(2);
    // Nobody reads the answer of either call.
    drop(rig.deliver(1, "Stop"));
    drop(rig.deliver(2, "PermissionRequest"));
    assert_eq!(rig.held(), 1);

    rig.router.release_agent(&id(2));

    assert_eq!(rig.held(), 0);
    assert_eq!(rig.log_lines(), [released(2, "agent-exit")]);
    assert_eq!(rig.row(1).status, AgentStatus::Waiting);
}

#[test]
fn neg_a_poisoned_holds_lock_does_not_take_the_router_down() {
    let rig = rig();
    rig.add_agent(1);
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        let _held = rig.router.holds();
        panic!("poisons the lock");
    }));
    assert!(panicked.is_err());

    let answer = rig.deliver(1, "PermissionRequest");
    assert_eq!(answer.try_recv(), Err(TryRecvError::Empty));
    rig.router.release_all();
    assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
}

#[test]
fn pos_holds_made_from_many_threads_are_all_kept_and_released() {
    let rig = rig();
    for n in 1..=8 {
        rig.add_agent(n);
    }
    let answers: Mutex<Vec<Receiver<HookReply>>> = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for n in 1..=8 {
            let (rig, answers) = (&rig, &answers);
            scope.spawn(move || {
                let answer = rig.deliver(n, "PermissionRequest");
                answers.lock().unwrap().push(answer);
            });
        }
    });
    assert_eq!(rig.held(), 8);

    rig.router.release_all();

    let answers = answers.into_inner().unwrap();
    assert_eq!(answers.len(), 8);
    for answer in &answers {
        assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
    }
}

/// An ingress that gives its calls in order and then fails the thread that asks for one more, so
/// that a test can end the router's endless loop.
struct Scripted(Mutex<Vec<HookCall>>);

impl HookIngress for Scripted {
    fn next(&self) -> HookCall {
        let mut calls = self.0.lock().unwrap();
        assert!(!calls.is_empty(), "the script is used up");
        calls.remove(0)
    }
}

#[test]
fn pos_run_delivers_each_call_of_the_ingress_in_order() {
    let rig = rig();
    rig.add_agent(1);
    let mut answers = Vec::new();
    let mut calls = Vec::new();
    for event in [
        "Stop",
        "PermissionRequest",
        "PermissionRequest",
        "UserPromptSubmit",
    ] {
        let (reply, answer) = mpsc::channel();
        let body = json!({"hook_event_name": event});
        calls.push(HookCall {
            agent: id(1),
            event,
            body,
            reply,
        });
        answers.push(answer);
    }
    let router = Arc::clone(&rig.router);
    let ingress = Scripted(Mutex::new(calls));

    let router_thread = thread::spawn(move || router.run(&ingress));

    // The loop never returns: it ends only when the script is used up and the thread fails.
    assert!(router_thread.join().is_err());
    assert_eq!(answers[0].try_recv(), Ok(HookReply::Empty));
    assert_eq!(answers[1].try_recv(), Err(TryRecvError::Empty));
    assert_eq!(answers[2].try_recv(), Ok(HookReply::Refused("second-hold")));
    assert_eq!(answers[3].try_recv(), Ok(HookReply::Empty));
    assert_eq!(rig.row(1).reason, "hook:UserPromptSubmit");
    assert_eq!(rig.held(), 1);
}

/// A table whose one agent runs when the router asks what a hook does, and is over by the time the
/// router keeps the call: the exit road has run `exited` already, found no hold, and gone.
struct EndsMidHook {
    live: AtomicBool,
    /// Whether the agent is still running once the table has answered.
    survives: bool,
}

impl HookTable for EndsMidHook {
    fn on_hook(
        &self,
        _agent: &AgentId,
        _raw: &RawHook,
        _runtime: &dyn AgentRuntime,
        _now_ms: u64,
    ) -> HookOutcome {
        self.live.store(self.survives, Ordering::SeqCst);
        HookOutcome::Hold
    }

    fn is_live(&self, _agent: &AgentId) -> bool {
        self.live.load(Ordering::SeqCst)
    }
}

/// A router over `table`, with the log's lines kept in memory.
fn router_over(table: EndsMidHook) -> (HookRouter, Arc<Mutex<Vec<String>>>) {
    let events: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&events);
    let log: HookLog = Arc::new(move |event| {
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event.to_string());
    });
    let router = HookRouter::new(
        Arc::new(table),
        Arc::new(FakeRuntime),
        Arc::new(FakeClock::new()),
        log,
        Arc::new(|_, _| {}),
        HOLD_TIMEOUT,
    );
    (router, events)
}

fn permission_request(router: &HookRouter, n: u8) -> Receiver<HookReply> {
    let (reply, answer) = mpsc::channel();
    router.deliver(HookCall {
        agent: id(n),
        event: "PermissionRequest",
        body: json!({"hook_event_name": "PermissionRequest"}),
        reply,
    });
    answer
}

#[test]
fn neg_a_permission_request_of_an_agent_that_ended_meanwhile_is_not_held() {
    let (router, events) = router_over(EndsMidHook {
        live: AtomicBool::new(true),
        survives: false,
    });

    let answer = permission_request(&router, 1);

    // Answered at once, with no one left to release it: not held for the length of the timeout.
    assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
    assert_eq!(router.holds().len(), 0);
    assert_eq!(
        *events.lock().unwrap(),
        [released(1, "agent-exit")],
        "released as an exit releases it"
    );
}

#[test]
fn pos_a_permission_request_of_an_agent_that_still_runs_is_held() {
    let (router, events) = router_over(EndsMidHook {
        live: AtomicBool::new(true),
        survives: true,
    });

    let answer = permission_request(&router, 1);

    assert_eq!(answer.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(router.holds().len(), 1);
    assert_eq!(*events.lock().unwrap(), Vec::<String>::new());
}
