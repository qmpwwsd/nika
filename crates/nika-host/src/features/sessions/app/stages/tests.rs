use std::sync::Mutex;

use nika_kernel::ids::AgentId;
use nika_kernel::proc::ProcStart;
use serde_json::{Value, json};

use super::*;
use crate::features::sessions::domain::identity::{AcceptedView, ChainResult, NoAgents, PeerFacts};
use crate::shared::caller::AgentRole;
use crate::shared::clock::FakeClock;
use crate::shared::limiter::{RATE_BURST, RATE_PER_SEC};
use crate::shared::pipeline::ConnInfo;

/// The facts of a live client outside every agent's tree.
fn user_facts() -> PeerFacts {
    PeerFacts {
        pid: 900,
        alive: true,
        start: Some(ProcStart(10)),
        accepted_at: ProcStart(20),
        chain: ChainResult::Root,
        outside_claude: false,
        exe: None,
    }
}

/// The stage of a host with no agent and no app, that reads its client as a user's.
fn identity() -> Identity {
    let peers = Arc::new(Recording::default());
    Identity::new(peers, Arc::new(NoAgents), Arc::new(Vec::new), None)
}

/// A port that reads every client as a user's, and keeps what it was asked: the accept's
/// facts and the roots.
#[derive(Default)]
struct Recording(Mutex<Vec<(AcceptedView, Vec<AgentRoot>)>>);

impl PeerIdentity for Recording {
    fn facts(&self, accepted: &AcceptedView, roots: &[AgentRoot]) -> PeerFacts {
        let asked = (accepted.clone(), roots.to_vec());
        self.0.lock().unwrap().push(asked);
        user_facts()
    }
}

fn ctx(op: OpName, args: Value) -> RequestCtx {
    let mut ctx = RequestCtx::new(ConnInfo::test());
    ctx.conn.facts = user_facts();
    ctx.begin(Vec::new());
    ctx.op = Some(op);
    ctx.req = Some(nika_kernel::proto::Request::new(1, op.as_str(), args));
    ctx
}

fn hello_as(client: &str) -> RequestCtx {
    let args = json!({"proto": [1, 0], "client": client, "version": "1"});
    ctx(OpName::Hello, args)
}

fn refused(code: ErrorCode) -> StageResult {
    StageResult::Reject(refusal(code))
}

#[test]
fn pos_hello_of_a_cli_or_app_client_outside_every_agent_makes_the_user() {
    for name in ["cli", "app"] {
        let mut ctx = hello_as(name);
        assert_eq!(identity().run(&mut ctx), StageResult::Continue, "{name}");
        assert_eq!(ctx.caller, Some(Caller::User), "{name}");
    }
}

#[test]
fn neg_hello_of_a_hook_outside_every_agent_is_forbidden_and_closes() {
    let mut ctx = hello_as("hook");
    assert_eq!(
        identity().run(&mut ctx),
        StageResult::RejectAndClose(refusal(ErrorCode::Forbidden))
    );
    assert_eq!(ctx.caller, None);
}

#[test]
fn pos_arrive_asks_the_port_with_the_accept_facts_and_the_roots_of_that_moment() {
    let root = AgentRoot {
        id: AgentId::from_bytes([0x11; 8]),
        pid: 700,
        start: ProcStart(5),
    };
    let started: Arc<Mutex<Vec<AgentRoot>>> = Arc::default();
    let now = Arc::clone(&started);
    let peers = Arc::new(Recording::default());
    let identity = Identity::new(
        Arc::clone(&peers) as _,
        Arc::new(NoAgents),
        Arc::new(move || now.lock().unwrap().clone()),
        None,
    );
    // An agent that starts after the stage was built is still asked about.
    started.lock().unwrap().push(root.clone());
    let accepted = AcceptedView {
        pid: 900,
        at: ProcStart(20),
        start: Some(ProcStart(10)),
        exe: None,
    };

    let facts = identity.arrive(&accepted);

    assert_eq!(facts, user_facts());
    assert_eq!(*peers.0.lock().unwrap(), [(accepted, vec![root])]);
}

#[test]
fn pos_hello_decides_with_the_facts_of_the_accept_and_reads_none_again() {
    let peers = Arc::new(Recording::default());
    let identity = Identity::new(
        Arc::clone(&peers) as _,
        Arc::new(NoAgents),
        Arc::new(Vec::new),
        None,
    );
    let mut ctx = hello_as("cli");
    // Facts that differ from what the port would answer: a client that is gone.
    ctx.conn.facts = PeerFacts::unread(900, ProcStart(20));

    let got = identity.run(&mut ctx);

    assert_eq!(
        got,
        StageResult::RejectAndClose(refusal(ErrorCode::Forbidden))
    );
    assert_eq!(*peers.0.lock().unwrap(), []);
}

#[test]
fn neg_hello_of_a_remote_client_is_unsupported_and_makes_no_caller() {
    let mut ctx = hello_as("remote");
    assert_eq!(identity().run(&mut ctx), refused(ErrorCode::Unsupported));
    assert_eq!(ctx.caller, None);
}

#[test]
fn neg_hello_arguments_of_the_wrong_shape_are_invalid_and_make_no_caller() {
    for args in [
        json!({}),
        json!({"proto": [1, 0], "client": "cli"}),
        json!({"proto": [1, 0], "client": "browser", "version": "1"}),
        json!({"proto": [1, 0], "client": "cli", "version": "1", "extra": 1}),
        json!([1, 0]),
        Value::Null,
    ] {
        let mut ctx = ctx(OpName::Hello, args.clone());
        assert_eq!(
            identity().run(&mut ctx),
            refused(ErrorCode::Invalid),
            "{args}"
        );
        assert_eq!(ctx.caller, None, "{args}");
    }
}

#[test]
fn neg_a_second_hello_is_invalid_and_keeps_the_caller() {
    let identity = identity();
    let mut ctx = hello_as("cli");
    assert_eq!(identity.run(&mut ctx), StageResult::Continue);
    assert_eq!(identity.run(&mut ctx), refused(ErrorCode::Invalid));
    assert_eq!(ctx.caller, Some(Caller::User));
}

#[test]
fn neg_any_op_but_hello_before_hello_is_forbidden() {
    for op in [
        OpName::Ping,
        OpName::Status,
        OpName::Shutdown,
        OpName::AgentSpawn,
        OpName::HookDeliver,
    ] {
        let mut ctx = ctx(op, json!({}));
        assert_eq!(
            identity().run(&mut ctx),
            refused(ErrorCode::Forbidden),
            "{op:?}"
        );
        assert_eq!(ctx.caller, None);
    }
}

#[test]
fn pos_an_op_after_hello_goes_on() {
    let mut ctx = ctx(OpName::Ping, json!({}));
    ctx.caller = Some(Caller::User);
    assert_eq!(identity().run(&mut ctx), StageResult::Continue);
}

#[test]
fn neg_identity_without_a_decoded_request_is_an_internal_error() {
    let mut ctx = RequestCtx::new(ConnInfo::test());
    assert_eq!(identity().run(&mut ctx), refused(ErrorCode::Internal));
}

#[test]
fn pos_caps_allow_hello_ping_and_status_for_the_user() {
    for op in [OpName::Hello, OpName::Ping, OpName::Status] {
        let mut ctx = ctx(op, json!({}));
        ctx.caller = Some(Caller::User);
        assert_eq!(Caps.run(&mut ctx), StageResult::Continue, "{op:?}");
    }
}

#[test]
fn pos_caps_let_the_verified_app_shut_down() {
    let mut ctx = ctx(OpName::Shutdown, json!({"end_agents": true}));
    ctx.caller = Some(Caller::VerifiedApp);
    assert_eq!(Caps.run(&mut ctx), StageResult::Continue);
}

#[test]
fn neg_caps_refuse_shutdown_for_every_caller_but_the_app() {
    let callers = [
        Caller::User,
        Caller::Agent {
            id: AgentId::from_bytes([0x11; 8]),
            role: AgentRole::Orchestrator,
        },
        Caller::Hook {
            agent: AgentId::from_bytes([0x11; 8]),
        },
        Caller::OutsideAgent,
    ];
    for caller in callers {
        let mut ctx = ctx(OpName::Shutdown, json!({"end_agents": true}));
        ctx.caller = Some(caller.clone());
        assert_eq!(
            Caps.run(&mut ctx),
            refused(ErrorCode::Forbidden),
            "{caller:?}"
        );
    }
}

/// The host's `rate` stage on a clock that stands still.
fn rate() -> Rate {
    let clock = Arc::new(FakeClock::new());
    Rate::new(Arc::new(RateLimiter::new(RATE_PER_SEC, RATE_BURST, clock)))
}

fn asks(rate: &Rate, caller: &Caller) -> (StageResult, Option<CallerKey>) {
    let mut ctx = ctx(OpName::Ping, json!({}));
    ctx.caller = Some(caller.clone());
    (rate.run(&mut ctx), ctx.key)
}

#[test]
fn neg_rate_refuses_the_request_over_the_limit_as_rate_limited() {
    let rate = rate();
    for n in 1..=RATE_BURST {
        assert_eq!(asks(&rate, &Caller::User).0, StageResult::Continue, "{n}");
    }
    assert_eq!(
        asks(&rate, &Caller::User).0,
        refused(ErrorCode::RateLimited)
    );
    assert_eq!(asks(&rate, &Caller::VerifiedApp).0, StageResult::Continue);
}

#[test]
fn pos_rate_counts_each_kind_of_caller_for_its_own_key() {
    let id = || AgentId::from_bytes([0x11; 8]);
    let agent = Caller::Agent {
        id: id(),
        role: AgentRole::Agent,
    };
    for (caller, key) in [
        (Caller::User, CallerKey::User),
        (Caller::VerifiedApp, CallerKey::App),
        (agent, CallerKey::Agent(id())),
        (Caller::Hook { agent: id() }, CallerKey::Hook(id())),
        (Caller::OutsideAgent, CallerKey::Outside),
    ] {
        assert_eq!(asks(&rate(), &caller).1, Some(key), "{caller:?}");
    }
}

#[test]
fn neg_rate_without_a_caller_fails_closed() {
    let mut ctx = ctx(OpName::Ping, json!({}));
    assert_eq!(rate().run(&mut ctx), refused(ErrorCode::Internal));
    assert_eq!(ctx.key, None);
}

#[test]
fn neg_caps_without_a_caller_or_an_op_fail_closed() {
    let mut no_caller = ctx(OpName::Ping, json!({}));
    assert_eq!(Caps.run(&mut no_caller), refused(ErrorCode::Forbidden));
    let mut no_op = RequestCtx::new(ConnInfo::test());
    no_op.caller = Some(Caller::User);
    assert_eq!(Caps.run(&mut no_op), refused(ErrorCode::Internal));
}
