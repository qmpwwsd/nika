//! The real pipeline and the host's real ops, with peers and agents that the test makes up: what
//! a connection is told at `hello` and what it may ask afterwards.

use std::path::PathBuf;
use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};
use nika_kernel::ops::OpName;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::{Answer, CallerKind, HelloReply, Request};
use serde_json::{Value, from_value, json, to_vec};

use super::*;
use crate::features::sessions::{
    AcceptedView, AgentLookup, AgentRecord, AgentRole, AgentRoot, AgentState, ChainResult,
    FakePeerIdentity, PeerFacts, PeerIdentity,
};
use crate::shared::config_fixture::ConfigDir;
use crate::shared::optable::ArgCheck;
use crate::shared::pipeline::{ConnInfo, PipelineOutcome, RequestCtx, refusal};

/// The desktop app of these tests.
const APP: &str = "/opt/nika/nika-app";

/// The one agent of these tests.
fn agent_id() -> AgentId {
    AgentId::from_bytes([0x11; 8])
}

/// That agent's token.
fn token() -> String {
    "11".repeat(32)
}

fn label() -> (ProjectKey, AgentName) {
    (
        ProjectKey::parse("2222222222222222").unwrap(),
        AgentName::parse("demo").unwrap(),
    )
}

/// A table that knows the one agent, with this role and, unless the test takes it away, a label.
struct OneAgent {
    role: AgentRole,
    label: Option<(ProjectKey, AgentName)>,
}

impl OneAgent {
    fn of(role: AgentRole) -> Self {
        Self {
            role,
            label: Some(label()),
        }
    }
}

impl AgentLookup for OneAgent {
    fn by_token(&self, given: &str) -> Option<AgentId> {
        (given == token()).then(agent_id)
    }

    fn role(&self, id: AgentId) -> Option<AgentRole> {
        (id == agent_id()).then_some(self.role)
    }

    fn is_live(&self, id: &AgentId) -> bool {
        *id == agent_id()
    }

    fn label(&self, id: AgentId) -> Option<(ProjectKey, AgentName)> {
        self.label.clone().filter(|_| id == agent_id())
    }
}

/// A live client that started before it was accepted, whose walk ended at `chain`.
fn facts(chain: ChainResult) -> PeerFacts {
    PeerFacts {
        pid: 900,
        alive: true,
        start: Some(ProcStart(10)),
        accepted_at: ProcStart(20),
        chain,
        outside_claude: false,
        exe: None,
    }
}

fn user_facts() -> PeerFacts {
    facts(ChainResult::Root)
}

fn agent_facts() -> PeerFacts {
    facts(ChainResult::Agent(agent_id()))
}

/// One connection to the host as `compose` builds it, without the channel.
struct Connection {
    pipeline: Pipeline,
    table: Arc<OpTable>,
    peers: Arc<FakePeerIdentity>,
    ctx: RequestCtx,
    last_id: u32,
}

impl Connection {
    /// A connection to a host that reads its client as `facts`, one for each time it asks, and
    /// knows `agents`. `more` may add ops to the host's own.
    fn with_ops(
        facts: Vec<PeerFacts>,
        agents: OneAgent,
        more: impl FnOnce(OpTable) -> OpTable,
    ) -> Self {
        let sessions = Arc::new(Sessions::new());
        let info = HostInfo {
            version: "1.0.0-dev.1".to_owned(),
            pid: 4242,
        };
        let service = Arc::new(HostService::new(info, Arc::clone(&sessions), PROTO));
        let table = Arc::new(more(host::register(OpTable::new(), &service)));
        let peers = Arc::new(FakePeerIdentity::sequence(facts));
        let identity = Identity::new(
            Arc::clone(&peers) as _,
            Arc::new(agents),
            Arc::new(Vec::new),
            Some(PathBuf::from(APP)),
        );
        // As the server does at the accept: the facts are read before any frame.
        let info = accepted_by(&identity);
        Self {
            pipeline: pipeline(
                &table,
                &sessions,
                PROTO,
                identity,
                limiter_over(Arc::new(SystemClock)),
                Arc::new(|_| false),
            ),
            table,
            peers,
            ctx: RequestCtx::new(info),
            last_id: 0,
        }
    }

    fn new(facts: Vec<PeerFacts>) -> Self {
        Self::with_ops(facts, OneAgent::of(AgentRole::Agent), |table| table)
    }

    fn send(&mut self, op: OpName, args: Value) -> PipelineOutcome {
        self.last_id += 1;
        let request = Request::new(self.last_id, op.as_str(), args);
        self.ctx.begin(to_vec(&request).unwrap());
        self.pipeline.run(&mut self.ctx, &self.table)
    }

    fn hello(&mut self, client: &str) -> PipelineOutcome {
        self.send(OpName::Hello, hello_args(client))
    }

    /// The `data` of the answer to a request the host takes.
    fn ok(&mut self, op: OpName, args: Value) -> Value {
        match self.send(op, args) {
            PipelineOutcome::Answer(Answer::Ok { data, .. }) => data,
            other => panic!("{op:?}: {other:?}"),
        }
    }

    /// The reply to a `hello` the host takes.
    fn welcomed(&mut self, client: &str) -> HelloReply {
        from_value(self.ok(OpName::Hello, hello_args(client))).unwrap()
    }

    /// The refusal of the last request, with the connection left open.
    fn refusing(&self, code: ErrorCode) -> PipelineOutcome {
        PipelineOutcome::Answer(self.err(refusal(code)))
    }

    /// The refusal of the last request, which ends the connection.
    fn closing(&self, code: ErrorCode) -> PipelineOutcome {
        PipelineOutcome::AnswerAndClose(self.err(refusal(code)))
    }

    fn err(&self, err: ErrorBody) -> Answer {
        Answer::Err {
            id: self.last_id,
            err,
        }
    }
}

/// A connection whose facts `identity` read at its accept.
fn accepted_by(identity: &Identity) -> ConnInfo {
    let mut info = ConnInfo::test();
    info.facts = identity.arrive(&AcceptedView {
        pid: info.facts.pid,
        at: info.facts.accepted_at,
        start: None,
        exe: None,
    });
    info
}

fn hello_args(client: &str) -> Value {
    json!({"proto": [1, 0], "client": client, "version": "1"})
}

fn hello_with_token(token: &str) -> Value {
    json!({"proto": [1, 0], "client": "cli", "version": "1", "agent_token": token})
}

#[test]
fn neg_hello_from_a_dead_peer_is_forbidden_and_closes() {
    let dead = PeerFacts {
        alive: false,
        start: None,
        chain: ChainResult::Unresolved,
        ..user_facts()
    };
    let mut conn = Connection::new(vec![dead]);

    let outcome = conn.hello("cli");

    assert_eq!(outcome, conn.closing(ErrorCode::Forbidden));
    assert_eq!(conn.ctx.caller, None);
}

#[test]
fn pos_agent_hello_reports_kind_agent_with_project_and_name() {
    let mut conn = Connection::new(vec![agent_facts()]);

    let reply = conn.welcomed("cli");

    let (project, name) = label();
    assert_eq!(reply.caller.kind, CallerKind::Agent);
    assert_eq!(reply.caller.project, Some(project));
    assert_eq!(reply.caller.name, Some(name));
}

#[test]
fn pos_a_hook_is_told_it_is_its_agent() {
    // An orchestrator's hook: the kind is `agent` whatever the agent's role.
    let agents = OneAgent::of(AgentRole::Orchestrator);
    let mut conn = Connection::with_ops(vec![agent_facts()], agents, |table| table);

    let reply = conn.welcomed("hook");

    let (project, name) = label();
    assert_eq!(reply.caller.kind, CallerKind::Agent);
    assert_eq!(reply.caller.project, Some(project));
    assert_eq!(reply.caller.name, Some(name));
}

#[test]
fn pos_the_user_and_an_outside_agent_are_told_no_project_or_name() {
    let outside = PeerFacts {
        outside_claude: true,
        ..user_facts()
    };
    for (facts, kind) in [
        (user_facts(), CallerKind::User),
        (outside, CallerKind::OutsideAgent),
    ] {
        let reply = Connection::new(vec![facts]).welcomed("cli");

        assert_eq!(reply.caller.kind, kind);
        assert_eq!((reply.caller.project, reply.caller.name), (None, None));
    }
}

#[test]
fn neg_an_agent_the_table_cannot_name_is_forbidden_and_closes() {
    for client in ["cli", "hook"] {
        let agents = OneAgent {
            label: None,
            ..OneAgent::of(AgentRole::Agent)
        };
        let mut conn = Connection::with_ops(vec![agent_facts()], agents, |table| table);

        let outcome = conn.hello(client);

        assert_eq!(outcome, conn.closing(ErrorCode::Forbidden), "{client}");
        assert_eq!(conn.ctx.caller, None, "{client}");
    }
}

#[test]
fn neg_agent_calling_ping_is_forbidden() {
    let mut conn = Connection::new(vec![agent_facts()]);
    conn.welcomed("cli");

    let outcome = conn.send(OpName::Ping, json!({}));

    assert_eq!(outcome, conn.refusing(ErrorCode::Forbidden));
}

#[test]
fn pos_identity_is_fixed_at_hello() {
    // Asked again, the host would take the client for the agent.
    let mut conn = Connection::new(vec![user_facts(), agent_facts()]);

    assert_eq!(conn.welcomed("cli").caller.kind, CallerKind::User);
    conn.ok(OpName::Ping, json!({}));
    conn.ok(OpName::Status, json!({}));

    assert_eq!(conn.peers.asked(), 1);
}

#[test]
fn neg_a_second_hello_reads_no_facts_again() {
    let mut conn = Connection::new(vec![user_facts(), agent_facts()]);
    conn.welcomed("cli");

    let outcome = conn.hello("cli");

    assert_eq!(outcome, conn.refusing(ErrorCode::Invalid));
    assert_eq!(conn.peers.asked(), 1);
    conn.ok(OpName::Ping, json!({}));
}

#[test]
fn neg_a_remote_client_is_refused_and_its_hello_reads_no_fact() {
    let mut conn = Connection::new(vec![user_facts()]);

    let outcome = conn.hello("remote");

    assert_eq!(outcome, conn.refusing(ErrorCode::Unsupported));
    // The one read is the accept's.
    assert_eq!(conn.peers.asked(), 1);
}

#[test]
fn neg_a_token_that_is_not_the_agents_of_the_tree_is_forbidden() {
    for (facts, token) in [(user_facts(), token()), (agent_facts(), "22".repeat(32))] {
        let mut conn = Connection::new(vec![facts]);

        let outcome = conn.send(OpName::Hello, hello_with_token(&token));

        assert_eq!(outcome, conn.closing(ErrorCode::Forbidden));
    }
}

#[test]
fn pos_an_agent_with_its_own_token_is_that_agent() {
    let mut conn = Connection::new(vec![agent_facts()]);

    let data = conn.ok(OpName::Hello, hello_with_token(&token()));

    let reply: HelloReply = from_value(data).unwrap();
    assert_eq!(reply.caller.kind, CallerKind::Agent);
}

/// Agent 1 of the table the host keeps, as the start road leaves it: working, with the token of
/// [`token`].
fn live_agent_record() -> AgentRecord {
    AgentRecord {
        id: agent_id(),
        project: label().0,
        name: label().1,
        model: ModelId::parse("claude-haiku-5-5").unwrap(),
        role: AgentRole::Agent,
        session: SessionId::from_random([0x11; 16]),
        process: None,
        agent_token: AgentToken::from_bytes([0x11; 32]),
        hook_token: HookToken::from_bytes([0x91; 32]),
        state: AgentState::started(0),
    }
}

/// Reads every client as one that sits in the process tree of pid 700, and says so as the OS
/// reading does: it is that agent's only when the roots it is given hold a root with that pid.
struct BelowPid700;

impl PeerIdentity for BelowPid700 {
    fn facts(&self, _: &AcceptedView, roots: &[AgentRoot]) -> PeerFacts {
        let held = roots.iter().find(|root| root.pid == 700);
        facts(held.map_or(ChainResult::Root, |root| {
            ChainResult::Agent(root.id.clone())
        }))
    }
}

/// What the `hello` of a `cli` client with `token` is answered, over the `identity` stage
/// [`identity_over`] makes for the agent table `sessions` and a peer that reads as
/// [`BelowPid700`].
fn hello_to_the_hosts_identity(sessions: &Arc<Sessions>, token: &str) -> PipelineOutcome {
    let identity = identity_over(Arc::new(BelowPid700), sessions, None);
    let info = HostInfo {
        version: "1.0.0-dev.1".to_owned(),
        pid: 4242,
    };
    let service = Arc::new(HostService::new(info, Arc::clone(sessions), PROTO));
    let table = Arc::new(host::register(OpTable::new(), &service));
    let info = accepted_by(&identity);
    let pipeline = pipeline(
        &table,
        sessions,
        PROTO,
        identity,
        limiter_over(Arc::new(SystemClock)),
        Arc::new(|_| false),
    );
    let mut ctx = RequestCtx::new(info);
    let request = Request::new(1, OpName::Hello.as_str(), hello_with_token(token));
    ctx.begin(to_vec(&request).unwrap());
    pipeline.run(&mut ctx, &table)
}

#[test]
fn pos_the_hosts_identity_knows_the_agents_of_its_table_and_their_roots() {
    // An agent with a live process in the table, a client in that process's tree, and its token:
    // the host takes the client for the agent. It fails if the identity is given no table of
    // agents, or no roots.
    let sessions = Arc::new(Sessions::new());
    sessions.insert(live_agent_record()).unwrap();
    assert!(sessions.set_process(&agent_id(), 700, ProcStart(10)));

    let outcome = hello_to_the_hosts_identity(&sessions, &token());

    let PipelineOutcome::Answer(Answer::Ok { data, .. }) = outcome else {
        panic!("{outcome:?}");
    };
    let reply: HelloReply = from_value(data).unwrap();
    assert_eq!(reply.caller.kind, CallerKind::Agent);
    assert_eq!(reply.caller.name, Some(label().1));
}

#[test]
fn neg_the_hosts_identity_gives_a_client_no_agent_without_a_root_in_the_table() {
    // The same agent, with no process noted: its tree has no root, the client is the user's, and
    // the agent's token does not fit the user.
    let sessions = Arc::new(Sessions::new());
    sessions.insert(live_agent_record()).unwrap();

    let outcome = hello_to_the_hosts_identity(&sessions, &token());

    assert_eq!(
        outcome,
        PipelineOutcome::AnswerAndClose(Answer::Err {
            id: 1,
            err: refusal(ErrorCode::Forbidden),
        })
    );
}

/// A table with an `agent.spawn` whose arguments never pass their check.
fn spawn_with_bad_args(table: OpTable) -> OpTable {
    let check: ArgCheck = |_| Err(refusal(ErrorCode::Invalid));
    table.with(OpName::AgentSpawn, check, Box::new(|_| Ok(json!({}))))
}

#[test]
fn neg_caps_run_before_args() {
    let agents = OneAgent::of(AgentRole::Orchestrator);
    let mut conn = Connection::with_ops(vec![agent_facts()], agents, spawn_with_bad_args);
    conn.welcomed("cli");

    let outcome = conn.send(OpName::AgentSpawn, json!({}));

    assert_eq!(outcome, conn.refusing(ErrorCode::Forbidden));
}

#[test]
fn pos_args_are_checked_for_a_caller_the_caps_allow() {
    // The other half of `neg_caps_run_before_args`: the check there does refuse.
    let agents = OneAgent::of(AgentRole::Agent);
    let mut conn = Connection::with_ops(vec![user_facts()], agents, spawn_with_bad_args);
    conn.welcomed("cli");

    let outcome = conn.send(OpName::AgentSpawn, json!({}));

    assert_eq!(outcome, conn.refusing(ErrorCode::Invalid));
}

/// What an `agent.spawn` of the spawner of these tests takes.
fn spawn_args() -> Value {
    json!({
        "project": agents::PROJECT,
        "name": "worker",
        "model": "claude-haiku-5-5",
        "brief": "say hello now",
    })
}

/// A connection to a host with the real `agent.spawn`, over a table of its own and a terminal that
/// starts nothing and counts what it was asked to start.
fn spawning(
    facts: PeerFacts,
    known: OneAgent,
) -> (Connection, Arc<Sessions>, Arc<agents::RecordingPty>) {
    let sessions = Arc::new(Sessions::new());
    let pty = agents::live_pty();
    let spawner = Arc::new(agents::working_spawner(
        Arc::clone(&sessions),
        Arc::clone(&pty),
    ));
    let conn = Connection::with_ops(vec![facts], known, |table| {
        agents::register(table, &spawner)
    });
    (conn, sessions, pty)
}

#[test]
fn neg_agent_caller_cannot_spawn_in_e1() {
    for role in [AgentRole::Agent, AgentRole::Orchestrator] {
        let (mut conn, sessions, pty) = spawning(agent_facts(), OneAgent::of(role));
        conn.welcomed("cli");

        let outcome = conn.send(OpName::AgentSpawn, spawn_args());

        assert_eq!(outcome, conn.refusing(ErrorCode::Forbidden), "{role:?}");
        assert_eq!(pty.spawned(), 0, "{role:?}: nothing was started");
        assert_eq!(sessions.agent_count(), 0, "{role:?}: nothing was recorded");
    }
}

#[test]
fn neg_agent_spawn_of_the_default_build_is_not_found_for_any_project_and_starts_nothing() {
    // The projects and the `claude` of a build with no test fakes: an empty list and no program.
    let sessions = Arc::new(Sessions::new());
    let pty = agents::live_pty();
    let config = ConfigDir::new();
    let spawner = Arc::new(agents::spawner_over(
        Arc::clone(&sessions),
        Arc::clone(&pty),
        Arc::new(agents::registered_over(&config)),
        Arc::new(agents::NoClaude),
    ));
    let mut conn = Connection::with_ops(
        vec![user_facts()],
        OneAgent::of(AgentRole::Agent),
        |table| agents::register(table, &spawner),
    );
    conn.welcomed("cli");

    let outcome = conn.send(OpName::AgentSpawn, spawn_args());

    assert_eq!(outcome, conn.refusing(ErrorCode::NotFound));
    assert_eq!(pty.spawned(), 0, "nothing was started");
    assert_eq!(sessions.agent_count(), 0, "nothing was recorded");
}

#[test]
fn pos_a_user_caller_spawns_through_the_real_pipeline() {
    // The other half of `neg_agent_caller_cannot_spawn_in_e1`: the same request is taken.
    let (mut conn, sessions, pty) = spawning(user_facts(), OneAgent::of(AgentRole::Agent));
    conn.welcomed("cli");

    let data = conn.ok(OpName::AgentSpawn, spawn_args());

    assert_eq!(data["name"], "worker");
    assert_eq!(pty.spawned(), 1);
    assert_eq!(sessions.agent_count(), 1);
}

#[test]
fn pos_a_client_running_the_app_may_shut_down() {
    let app = PeerFacts {
        exe: Some(PathBuf::from(APP)),
        ..user_facts()
    };
    let mut conn = Connection::new(vec![app]);

    assert_eq!(conn.welcomed("app").caller.kind, CallerKind::User);

    conn.ok(OpName::Shutdown, json!({"end_agents": false}));
}

#[test]
fn neg_a_client_running_another_program_may_not_shut_down() {
    let other = PeerFacts {
        exe: Some(PathBuf::from("/opt/other/nika-app")),
        ..user_facts()
    };
    let mut conn = Connection::new(vec![other]);
    conn.welcomed("app");

    let outcome = conn.send(OpName::Shutdown, json!({"end_agents": false}));

    assert_eq!(outcome, conn.refusing(ErrorCode::Forbidden));
}
