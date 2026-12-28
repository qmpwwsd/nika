//! Tests of the agent table: what `Sessions` keeps, who sees which row and which token finds which
//! agent. Ids, tokens and session ids are synthetic values made at run time.

use std::sync::Arc;
use std::thread;

use nika_kernel::error::ErrorCode;
use nika_kernel::ids::{AgentToken, HookToken, ModelId, SessionId};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{AgentStatus, Request};
use serde_json::json;

use super::*;
use crate::features::sessions::domain::identity::{
    AcceptedView, ChainResult, PeerFacts, PeerIdentity,
};
use crate::features::sessions::domain::status::StatusReason;
use crate::shared::pipeline::{ConnInfo, RequestCtx, Stage, StageResult, refusal};

const PROJECT: &str = "2222222222222222";
const OTHER_PROJECT: &str = "3333333333333333";

fn id(n: u8) -> AgentId {
    AgentId::from_bytes([n; 8])
}

fn agent_token(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

fn hook_token(n: u8) -> String {
    format!("{:02x}", n.wrapping_add(0x80)).repeat(32)
}

/// A started agent number `n` with no process yet, named `name` in `project`.
fn record(n: u8, project: &str, name: &str) -> AgentRecord {
    AgentRecord {
        id: id(n),
        project: ProjectKey::parse(project).unwrap(),
        name: AgentName::parse(name).unwrap(),
        model: ModelId::parse("claude-haiku-5-5").unwrap(),
        role: AgentRole::Agent,
        session: SessionId::from_random([n; 16]),
        process: None,
        agent_token: AgentToken::parse(&agent_token(n)).unwrap(),
        hook_token: HookToken::parse(&hook_token(n)).unwrap(),
        state: AgentState::started(1_000),
    }
}

#[test]
fn pos_owned_gives_every_agent_with_its_session_ended_and_failed_ones_too() {
    let sessions = table_with_demo();
    sessions.insert(record(2, PROJECT, "two")).unwrap();
    sessions.insert(record(3, PROJECT, "three")).unwrap();
    exit(&sessions, 2, Some(0));
    exit(&sessions, 3, Some(1));
    sessions.revoke(&id(2));

    let owned = sessions.owned();

    let got: Vec<_> = owned
        .iter()
        .map(|one| (one.row.id.clone(), one.session.clone(), one.row.status))
        .collect();
    let session = |n: u8| SessionId::from_random([n; 16]);
    assert_eq!(
        got,
        [
            (id(1), session(1), AgentStatus::Working),
            (id(2), session(2), AgentStatus::Ended),
            (id(3), session(3), AgentStatus::Failed),
        ]
    );
    let rows: Vec<_> = owned.into_iter().map(|one| one.row).collect();
    assert_eq!(rows, sessions.rows(&Caller::User));
}

#[test]
fn neg_a_host_with_no_agent_owns_no_session() {
    assert!(Sessions::new().owned().is_empty());
}

/// A table with agent 1, `demo` of the first project, in it.
fn table_with_demo() -> Sessions {
    let sessions = Sessions::new();
    sessions.insert(record(1, PROJECT, "demo")).unwrap();
    sessions
}

fn agent(n: u8) -> Caller {
    Caller::Agent {
        id: id(n),
        role: AgentRole::Agent,
    }
}

fn exit(sessions: &Sessions, n: u8, code: Option<i32>) -> Option<AgentState> {
    sessions.apply(&id(n), AgentEvent::Exited { code }, None, 2_000)
}

/// A port that `hello` must not ask: the facts are those of the accept.
struct NotAsked;

impl PeerIdentity for NotAsked {
    fn facts(&self, accepted: &AcceptedView, _: &[AgentRoot]) -> PeerFacts {
        PeerFacts::unread(accepted.pid, accepted.at)
    }
}

/// What `hello` as `client`, with `token` when given, gets from a host whose agent table is
/// `sessions`, on a connection whose accept found it in the tree of agent 1.
fn hello_in_agent_1(sessions: &Arc<Sessions>, client: &str, token: Option<&str>) -> StageResult {
    let mut args = json!({"proto": [1, 0], "client": client, "version": "1"});
    if let Some(token) = token {
        args["agent_token"] = json!(token);
    }
    let identity = Identity::new(
        Arc::new(NotAsked),
        Arc::clone(sessions) as _,
        Arc::new(Vec::new),
        None,
    );
    let mut ctx = RequestCtx::new(ConnInfo::test());
    ctx.conn.facts = PeerFacts {
        pid: 900,
        alive: true,
        start: Some(ProcStart(10)),
        accepted_at: ProcStart(20),
        chain: ChainResult::Agent(id(1)),
        outside_claude: false,
        exe: None,
    };
    ctx.begin(Vec::new());
    ctx.op = Some(OpName::Hello);
    ctx.req = Some(Request::new(1, OpName::Hello.as_str(), args));
    identity.run(&mut ctx)
}

#[test]
fn neg_a_hello_after_its_agent_ended_is_forbidden() {
    let sessions = Arc::new(table_with_demo());
    for client in ["cli", "hook"] {
        let live = hello_in_agent_1(&sessions, client, None);
        assert_eq!(live, StageResult::Continue, "{client} while it runs");
    }
    exit(&sessions, 1, Some(0));

    let forbidden = StageResult::RejectAndClose(refusal(ErrorCode::Forbidden));
    let token = agent_token(1);
    for client in ["cli", "hook"] {
        for token in [None, Some(token.as_str())] {
            let got = hello_in_agent_1(&sessions, client, token);
            assert_eq!(got, forbidden, "{client} token={}", token.is_some());
        }
    }
}

#[test]
fn pos_an_inserted_agent_is_one_working_row_that_the_user_and_the_app_see() {
    let sessions = table_with_demo();
    let expected = vec![record(1, PROJECT, "demo").row()];
    assert_eq!(expected[0].status, AgentStatus::Working);
    assert_eq!(expected[0].reason, "start");
    assert_eq!(expected[0].since, 1_000);
    assert_eq!(sessions.rows(&Caller::User), expected);
    assert_eq!(sessions.rows(&Caller::VerifiedApp), expected);
}

#[test]
fn pos_rows_come_in_the_order_the_agents_were_inserted() {
    let sessions = table_with_demo();
    sessions.insert(record(2, PROJECT, "second")).unwrap();
    sessions.insert(record(3, PROJECT, "third")).unwrap();
    let ids: Vec<AgentId> = sessions
        .rows(&Caller::User)
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, [id(1), id(2), id(3)]);
}

#[test]
fn neg_second_live_agent_with_the_same_name_in_a_project_is_name_taken() {
    let sessions = table_with_demo();
    assert_eq!(
        sessions.insert(record(2, PROJECT, "demo")),
        Err(Refused::Why(ConflictReason::NameTaken))
    );
    assert_eq!(sessions.rows(&Caller::User).len(), 1);
    assert_eq!(sessions.agent_count(), 1);
    // A waiting agent is live too.
    let stop = AgentEvent::Stopped { background: false };
    sessions.apply(&id(1), stop, Some("Stop"), 1_500);
    assert_eq!(
        sessions.insert(record(2, PROJECT, "demo")),
        Err(Refused::Why(ConflictReason::NameTaken))
    );
}

#[test]
fn pos_same_name_in_another_project_or_after_the_first_ended() {
    let sessions = table_with_demo();
    sessions.insert(record(2, OTHER_PROJECT, "demo")).unwrap();
    // The first one ends, and then its name is free in its project again.
    exit(&sessions, 1, Some(0));
    sessions.insert(record(3, PROJECT, "demo")).unwrap();
    // A failed one frees the name too.
    sessions
        .apply(&id(3), AgentEvent::SpawnFailed, None, 3_000)
        .unwrap();
    sessions.insert(record(4, PROJECT, "demo")).unwrap();
    assert_eq!(sessions.rows(&Caller::User).len(), 4);
    assert_eq!(sessions.agent_count(), 2);
}

#[test]
fn neg_a_second_insert_of_a_known_id_is_refused_even_under_a_new_name() {
    let sessions = table_with_demo();
    assert_eq!(
        sessions.insert(record(1, PROJECT, "other")),
        Err(Refused::Why(ConflictReason::NameTaken))
    );
    // Also once the agent has ended: the id names one record for as long as the host runs.
    exit(&sessions, 1, Some(0));
    assert_eq!(
        sessions.insert(record(1, PROJECT, "other")),
        Err(Refused::Why(ConflictReason::NameTaken))
    );
    assert_eq!(sessions.rows(&Caller::User).len(), 1);
}

#[test]
fn pos_agent_caller_sees_only_its_own_row() {
    let sessions = table_with_demo();
    sessions.insert(record(2, PROJECT, "second")).unwrap();
    assert_eq!(
        sessions.rows(&agent(1)),
        vec![record(1, PROJECT, "demo").row()]
    );
    assert_eq!(
        sessions.rows(&agent(2)),
        vec![record(2, PROJECT, "second").row()]
    );
    // An agent the table does not know sees nothing.
    assert_eq!(sessions.rows(&agent(9)), Vec::new());
}

#[test]
fn neg_outside_agent_caller_sees_no_rows() {
    assert_eq!(table_with_demo().rows(&Caller::OutsideAgent), Vec::new());
}

#[test]
fn neg_hook_caller_sees_no_rows() {
    let hook = Caller::Hook { agent: id(1) };
    assert_eq!(table_with_demo().rows(&hook), Vec::new());
}

#[test]
fn pos_rows_keep_ended_and_failed_agents() {
    let sessions = table_with_demo();
    sessions.insert(record(2, PROJECT, "second")).unwrap();
    exit(&sessions, 1, Some(0));
    exit(&sessions, 2, Some(3));
    let rows = sessions.rows(&Caller::User);
    assert_eq!(
        rows.iter()
            .map(|row| (row.status, row.reason.as_str()))
            .collect::<Vec<_>>(),
        [
            (AgentStatus::Ended, "exit:0"),
            (AgentStatus::Failed, "exit:3")
        ]
    );
    assert_eq!(rows[0].since, 2_000);
    // The agent still sees its own ended row.
    assert_eq!(sessions.rows(&agent(1)), vec![rows[0].clone()]);
}

#[test]
fn pos_agent_count_counts_the_working_and_waiting_agents_only() {
    let sessions = Sessions::new();
    assert_eq!(sessions.agent_count(), 0);
    for n in 1..=4 {
        sessions
            .insert(record(n, PROJECT, &format!("agent-{n}")))
            .unwrap();
    }
    assert_eq!(sessions.agent_count(), 4);
    sessions.apply(
        &id(2),
        AgentEvent::Stopped { background: false },
        Some("Stop"),
        1_500,
    );
    assert_eq!(sessions.agent_count(), 4, "waiting is live");
    exit(&sessions, 3, Some(0));
    exit(&sessions, 4, Some(1));
    assert_eq!(sessions.agent_count(), 2);
}

#[test]
fn pos_is_live_is_true_for_a_working_or_waiting_agent_and_false_once_it_ended_or_failed() {
    let sessions = Sessions::new();
    for n in 1..=4 {
        sessions
            .insert(record(n, PROJECT, &format!("agent-{n}")))
            .unwrap();
    }
    sessions.apply(
        &id(2),
        AgentEvent::Stopped { background: false },
        Some("Stop"),
        1_500,
    );
    exit(&sessions, 3, Some(0));
    exit(&sessions, 4, Some(1));

    let live: Vec<_> = (1..=4).map(|n| sessions.is_live(&id(n))).collect();

    assert_eq!(live, [true, true, false, false]);
}

#[test]
fn neg_is_live_is_false_for_an_agent_the_table_does_not_know() {
    let sessions = table_with_demo();

    assert!(!sessions.is_live(&id(0xee)));
}

#[test]
fn pos_apply_moves_the_row_and_gives_the_new_state() {
    let sessions = table_with_demo();
    let stop = AgentEvent::Stopped { background: false };
    let state = sessions.apply(&id(1), stop, Some("Stop"), 5_000).unwrap();
    assert_eq!(state.status, AgentStatus::Waiting);
    assert_eq!(state.reason, StatusReason::Hook("Stop"));
    let row = sessions.rows(&Caller::User).remove(0);
    assert_eq!(
        (row.status, row.reason.as_str(), row.since),
        (AgentStatus::Waiting, "hook:Stop", 5_000)
    );
}

#[test]
fn neg_apply_to_an_unknown_agent_changes_nothing() {
    let sessions = table_with_demo();
    let before = sessions.rows(&Caller::User);
    assert_eq!(
        sessions.apply(&id(9), AgentEvent::SpawnFailed, None, 9_000),
        None
    );
    assert_eq!(sessions.rows(&Caller::User), before);
}

#[test]
fn neg_events_after_the_end_change_nothing_in_the_table() {
    let sessions = table_with_demo();
    exit(&sessions, 1, Some(0));
    let before = sessions.rows(&Caller::User);
    sessions.apply(
        &id(1),
        AgentEvent::PromptSubmitted,
        Some("UserPromptSubmit"),
        9_000,
    );
    exit(&sessions, 1, Some(7));
    assert_eq!(sessions.rows(&Caller::User), before);
}

#[test]
fn pos_tokens_find_their_agent() {
    let sessions = table_with_demo();
    sessions.insert(record(2, PROJECT, "second")).unwrap();
    assert_eq!(sessions.by_hook_token(&hook_token(1)), Some(id(1)));
    assert_eq!(sessions.by_hook_token(&hook_token(2)), Some(id(2)));
    assert_eq!(sessions.by_token(&agent_token(1)), Some(id(1)));
    assert_eq!(sessions.by_token(&agent_token(2)), Some(id(2)));
}

#[test]
fn neg_a_token_of_the_other_kind_or_an_unknown_one_finds_no_agent() {
    let sessions = table_with_demo();
    // Agent 0xab has hex letters in both tokens, so their upper-case forms differ from them.
    sessions.insert(record(0xab, PROJECT, "letters")).unwrap();
    assert_eq!(
        sessions.by_hook_token(&agent_token(1)),
        None,
        "agent token as hook token"
    );
    assert_eq!(
        sessions.by_token(&hook_token(1)),
        None,
        "hook token as agent token"
    );
    for wrong in [
        String::new(),
        "11".to_owned(),
        agent_token(9),
        format!("{}0", agent_token(1)),
        agent_token(0xab).to_uppercase(),
        hook_token(0xab).to_uppercase(),
    ] {
        assert_eq!(sessions.by_token(&wrong), None, "{wrong}");
        assert_eq!(sessions.by_hook_token(&wrong), None, "{wrong}");
    }
}

#[test]
fn neg_revoked_tokens_find_no_agent() {
    let sessions = table_with_demo();
    sessions.insert(record(2, PROJECT, "second")).unwrap();
    sessions.revoke(&id(1));
    assert_eq!(sessions.by_hook_token(&hook_token(1)), None);
    assert_eq!(sessions.by_token(&agent_token(1)), None);
    // The other agent keeps its tokens, and the revoked one keeps its row.
    assert_eq!(sessions.by_hook_token(&hook_token(2)), Some(id(2)));
    assert_eq!(sessions.by_token(&agent_token(2)), Some(id(2)));
    assert_eq!(sessions.rows(&Caller::User).len(), 2);
    assert_eq!(sessions.agent_count(), 2, "revoking does not end the agent");
    // Revoking an unknown agent, or twice, is harmless.
    sessions.revoke(&id(9));
    sessions.revoke(&id(1));
}

#[test]
fn neg_the_tokens_of_an_agent_that_ended_find_no_agent_even_unrevoked() {
    let sessions = table_with_demo();
    sessions.insert(record(2, PROJECT, "second")).unwrap();
    exit(&sessions, 1, Some(0));
    sessions.apply(&id(2), AgentEvent::SpawnFailed, None, 2_000);
    for n in [1, 2] {
        assert_eq!(sessions.by_hook_token(&hook_token(n)), None, "{n}");
        assert_eq!(sessions.by_token(&agent_token(n)), None, "{n}");
    }
}

#[test]
fn pos_role_and_label_of_a_known_agent() {
    let sessions = table_with_demo();
    assert_eq!(sessions.role(id(1)), Some(AgentRole::Agent));
    assert_eq!(
        sessions.label(id(1)),
        Some((
            ProjectKey::parse(PROJECT).unwrap(),
            AgentName::parse("demo").unwrap()
        ))
    );
    // An agent that ended is still known.
    exit(&sessions, 1, Some(0));
    assert_eq!(sessions.role(id(1)), Some(AgentRole::Agent));
    assert!(sessions.label(id(1)).is_some());
}

#[test]
fn neg_role_and_label_of_an_unknown_agent_are_none() {
    let sessions = table_with_demo();
    assert_eq!(sessions.role(id(9)), None);
    assert_eq!(sessions.label(id(9)), None);
}

#[test]
fn pos_roots_list_only_live_records_with_a_process() {
    let sessions = Sessions::new();
    for n in 1..=4 {
        sessions
            .insert(record(n, PROJECT, &format!("agent-{n}")))
            .unwrap();
    }
    assert!(sessions.set_process(&id(1), 700, ProcStart(5)));
    assert!(sessions.set_process(&id(3), 701, ProcStart(6)));
    assert!(sessions.set_process(&id(4), 702, ProcStart(7)));
    // Agent 2 has no process yet, and agent 4's has ended.
    exit(&sessions, 4, Some(0));
    assert_eq!(
        sessions.roots(),
        [
            AgentRoot {
                id: id(1),
                pid: 700,
                start: ProcStart(5)
            },
            AgentRoot {
                id: id(3),
                pid: 701,
                start: ProcStart(6)
            },
        ]
    );
}

#[test]
fn pos_exit_before_set_process_is_still_applied() {
    let sessions = table_with_demo();
    let state = exit(&sessions, 1, Some(3)).unwrap();
    assert_eq!(
        (state.status, state.reason.wire()),
        (AgentStatus::Failed, "exit:3".into())
    );
    // The process id comes late, and the ended agent is no root.
    assert!(sessions.set_process(&id(1), 700, ProcStart(5)));
    assert_eq!(sessions.roots(), Vec::new());
    assert_eq!(sessions.rows(&Caller::User)[0].status, AgentStatus::Failed);
}

#[test]
fn neg_set_process_of_an_unknown_agent_is_refused() {
    let sessions = table_with_demo();
    assert!(!sessions.set_process(&id(9), 700, ProcStart(5)));
    assert_eq!(sessions.roots(), Vec::new());
}

#[test]
fn pos_the_table_is_a_lookup_that_many_threads_share() {
    let sessions = Arc::new(Sessions::new());
    let lookup: Arc<dyn AgentLookup> = sessions.clone();
    thread::scope(|scope| {
        for n in 1..=8_u8 {
            let sessions = Arc::clone(&sessions);
            scope.spawn(move || {
                sessions
                    .insert(record(n, PROJECT, &format!("agent-{n}")))
                    .unwrap();
            });
        }
    });
    assert_eq!(sessions.agent_count(), 8);
    for n in 1..=8 {
        assert_eq!(lookup.by_token(&agent_token(n)), Some(id(n)), "{n}");
    }
}

#[test]
fn neg_threads_inserting_one_name_let_exactly_one_in() {
    let sessions = Sessions::new();
    let results: Vec<Result<(), Refused>> = thread::scope(|scope| {
        let tasks: Vec<_> = (1..=8_u8)
            .map(|n| {
                let sessions = &sessions;
                scope.spawn(move || sessions.insert(record(n, PROJECT, "demo")))
            })
            .collect();
        tasks.into_iter().map(|task| task.join().unwrap()).collect()
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(
        results
            .iter()
            .filter(|r| r.is_err())
            .all(|r| *r == Err(Refused::Why(ConflictReason::NameTaken)))
    );
    assert_eq!(sessions.rows(&Caller::User).len(), 1);
}
