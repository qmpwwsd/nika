//! Tests of the `agent.spawn` op on the wire: the arguments it takes, what it answers and the
//! kind of error each refusal is. The spawner behind it is the one of the fakes.

use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{AgentStatus, Request};
use serde_json::{Value, json};

use super::fake::{PROJECT, working_spawner};
use super::register;
use crate::features::agents::domain::fake::{RecordingPty, live_pty};
use crate::features::sessions::{Caller, Sessions, SpawnError};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, RequestCtx, refusal};

struct Rig {
    sessions: Arc<Sessions>,
    pty: Arc<RecordingPty>,
    table: OpTable,
}

impl Rig {
    fn over(pty: Arc<RecordingPty>) -> Self {
        let sessions = Arc::new(Sessions::new());
        let spawner = Arc::new(working_spawner(Arc::clone(&sessions), Arc::clone(&pty)));
        Self {
            sessions,
            pty,
            table: register(OpTable::new(), &spawner),
        }
    }

    fn working() -> Self {
        Self::over(live_pty())
    }

    fn check(&self, args: &Value) -> Result<(), ErrorBody> {
        (self.table.get(OpName::AgentSpawn).unwrap().check)(args)
    }

    fn call(&self, args: Value) -> Result<Value, ErrorBody> {
        self.check(&args)?;
        let mut ctx = RequestCtx::new(ConnInfo::test());
        ctx.begin(Vec::new());
        ctx.op = Some(OpName::AgentSpawn);
        ctx.req = Some(Request::new(1, OpName::AgentSpawn.as_str(), args));
        ctx.caller = Some(Caller::User);
        (self.table.get(OpName::AgentSpawn).unwrap().run)(&ctx)
    }
}

fn args() -> Value {
    json!({
        "project": PROJECT,
        "name": "demo",
        "model": "claude-haiku-5-5",
        "brief": "say hello",
    })
}

fn with(key: &str, value: Value) -> Value {
    let mut args = args();
    args[key] = value;
    args
}

fn invalid() -> Result<Value, ErrorBody> {
    Err(refusal(ErrorCode::Invalid))
}

#[test]
fn pos_the_agents_feature_serves_exactly_agent_spawn() {
    assert_eq!(Rig::working().table.ops(), [OpName::AgentSpawn]);
}

#[test]
fn pos_a_spawn_replies_the_id_the_name_and_the_session_and_lists_the_agent_working() {
    let rig = Rig::working();

    let reply = rig.call(args()).unwrap();

    let rows = rig.sessions.rows(&Caller::User);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, AgentStatus::Working);
    let plans = rig.pty.plans.lock().unwrap().clone();
    assert_eq!(plans.len(), 1);
    assert_eq!(reply["name"], "demo");
    assert_eq!(reply["id"], plans[0].0.as_str());
    let session = reply["session"].as_str().unwrap();
    assert_eq!(session.len(), 36);
    assert!(plans[0].1.args.iter().any(|arg| arg == session));
    assert_eq!(reply.as_object().unwrap().len(), 3, "{reply}");
}

#[test]
fn pos_a_brief_with_a_dash_quotes_newlines_and_unicode_goes_to_claude_as_given() {
    let rig = Rig::working();
    let brief = "--help \"quoted\" 'single'\nsecond line $HOME `x` ü 日本 🚀";

    rig.call(with("brief", json!(brief))).unwrap();

    let plans = rig.pty.plans.lock().unwrap().clone();
    assert_eq!(plans[0].1.args.last().unwrap(), brief);
}

#[test]
fn neg_arguments_of_the_wrong_shape_are_invalid_and_start_nothing() {
    let rig = Rig::working();
    let cases = [
        json!({}),
        json!([]),
        json!("demo"),
        json!(null),
        with("project", json!("abc")),
        with("project", json!(7)),
        with("name", json!("Demo")),
        with("name", json!("")),
        with("name", json!("a".repeat(41))),
        with("model", json!("gpt-4")),
        with("brief", json!("update")),
        with("brief", json!("")),
        with("brief", json!("two words\u{0}")),
        with("brief", json!(7)),
    ];
    for case in cases {
        assert_eq!(rig.call(case.clone()), invalid(), "{case}");
    }
    assert_eq!(rig.pty.spawned(), 0);
}

#[test]
fn neg_a_missing_field_or_an_unknown_one_is_invalid() {
    let rig = Rig::working();
    for key in ["project", "name", "model", "brief"] {
        let mut missing = args();
        missing.as_object_mut().unwrap().remove(key);
        assert_eq!(rig.call(missing), invalid(), "without {key}");
    }
    assert_eq!(rig.call(with("rc", json!(true))), invalid());
    assert_eq!(rig.call(with("cwd", json!("/etc"))), invalid());
    assert_eq!(rig.pty.spawned(), 0);
}

#[test]
fn neg_an_unknown_project_is_not_found() {
    let rig = Rig::working();

    let refused = rig.call(with("project", json!("9999999999999999")));

    assert_eq!(refused, Err(refusal(ErrorCode::NotFound)));
    assert_eq!(rig.pty.spawned(), 0);
}

#[test]
fn neg_a_live_name_is_a_conflict_with_the_reason_name_taken() {
    let rig = Rig::working();
    rig.call(args()).unwrap();

    let refused = rig.call(args()).unwrap_err();

    assert_eq!(refused.code, ErrorCode::Conflict);
    assert_eq!(
        refused.reason.as_deref(),
        Some(ConflictReason::NameTaken.as_str())
    );
    assert_eq!(refused.reason.as_deref(), Some("name-taken"));
    assert_eq!(refused.detail, None);
    assert_eq!(rig.pty.spawned(), 1);
}

#[test]
fn neg_a_terminal_that_does_not_start_is_unavailable_with_no_text() {
    let rig = Rig::over(Arc::new(RecordingPty::answering(Err(SpawnError))));

    let refused = rig.call(args()).unwrap_err();

    assert_eq!(refused, refusal(ErrorCode::Unavailable));
    let rows = rig.sessions.rows(&Caller::User);
    assert_eq!(
        (rows[0].status, rows[0].reason.as_str()),
        (AgentStatus::Failed, "spawn-error")
    );
}
