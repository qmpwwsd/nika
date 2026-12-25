//! Tests of `Sessions::on_hook`, with a runtime of its own so that the table is tested on its own:
//! what each outcome means, and that an ended agent or an unmapped event changes nothing.

use std::path::PathBuf;

use nika_kernel::ids::{AgentToken, HookToken, ModelId, SessionId};
use nika_kernel::proto::AgentStatus;
use serde_json::json;

use super::*;
use crate::features::sessions::domain::runtime::{
    AgentRuntime, HookOutcome, LaunchPlan, LaunchSpec, RawHook,
};
use crate::features::sessions::domain::status::StatusReason;

/// A runtime that maps five events and ignores every other one.
struct Stub;

impl AgentRuntime for Stub {
    fn launch(&self, spec: &LaunchSpec) -> LaunchPlan {
        LaunchPlan {
            program: spec.claude.clone(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: PathBuf::new(),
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

/// A table with the working agent 1 in it, started at 1 000.
fn table() -> Sessions {
    let sessions = Sessions::new();
    sessions
        .insert(AgentRecord {
            id: id(1),
            project: ProjectKey::parse("2222222222222222").unwrap(),
            name: AgentName::parse("demo").unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            role: AgentRole::Agent,
            session: SessionId::from_random([1; 16]),
            process: None,
            agent_token: AgentToken::from_bytes([1; 32]),
            hook_token: HookToken::from_bytes([2; 32]),
            state: AgentState::started(1_000),
        })
        .unwrap();
    sessions
}

fn raw(event: &'static str) -> RawHook {
    RawHook {
        event,
        body: json!({"hook_event_name": event}),
    }
}

fn state(sessions: &Sessions) -> AgentState {
    // `apply` of an event that moves nothing reads the state without changing it.
    sessions
        .apply(&id(1), AgentEvent::PermissionAsked, None, 9_999)
        .unwrap()
}

#[test]
fn pos_on_hook_applies_a_mapped_event_with_claudes_name_as_the_reason() {
    let sessions = table();
    let outcome = sessions.on_hook(&id(1), &raw("Stop"), &Stub, 2_000);
    assert_eq!(outcome, HookOutcome::Applied);
    let after = state(&sessions);
    assert_eq!(after.status, AgentStatus::Waiting);
    assert_eq!(after.reason, StatusReason::Hook("Stop"));
    assert_eq!(after.reason.wire(), "hook:Stop");
    assert_eq!(after.since_ms, 2_000);
    let outcome = sessions.on_hook(&id(1), &raw("PreToolUse"), &Stub, 3_000);
    assert_eq!(outcome, HookOutcome::Applied);
    assert_eq!(state(&sessions).reason.wire(), "hook:PreToolUse");
    // A SessionEnd is applied too: it marks the state and ends nothing.
    let outcome = sessions.on_hook(&id(1), &raw("SessionEnd"), &Stub, 4_000);
    assert_eq!(outcome, HookOutcome::Applied);
    assert!(state(&sessions).session_ended);
    assert_eq!(sessions.agent_count(), 1);
}

#[test]
fn pos_on_hook_holds_permission_requests_and_ignores_ended_agents() {
    let sessions = table();
    // A live agent's permission request is held, and it moves no status in E1.
    let before = state(&sessions);
    let outcome = sessions.on_hook(&id(1), &raw("PermissionRequest"), &Stub, 2_000);
    assert_eq!(outcome, HookOutcome::Hold);
    assert_eq!(state(&sessions), before);
    // The same for a waiting agent.
    sessions.on_hook(&id(1), &raw("Stop"), &Stub, 2_500);
    let outcome = sessions.on_hook(&id(1), &raw("PermissionRequest"), &Stub, 3_000);
    assert_eq!(outcome, HookOutcome::Hold);

    // Once the agent ended, the events of a late hook change nothing and nothing is held.
    sessions.apply(&id(1), AgentEvent::Exited { code: Some(0) }, None, 4_000);
    let ended = state(&sessions);
    assert_eq!(ended.status, AgentStatus::Ended);
    for event in ["Stop", "PreToolUse", "SessionEnd", "PermissionRequest"] {
        let outcome = sessions.on_hook(&id(1), &raw(event), &Stub, 5_000);
        assert_eq!(outcome, HookOutcome::Ignored, "{event}");
        assert_eq!(state(&sessions), ended, "{event}");
    }
}

#[test]
fn neg_on_hook_ignores_a_failed_agent_too() {
    let sessions = table();
    sessions.apply(&id(1), AgentEvent::SpawnFailed, None, 2_000);
    let failed = state(&sessions);
    assert_eq!(failed.status, AgentStatus::Failed);
    for event in ["UserPromptSubmit", "PermissionRequest"] {
        let outcome = sessions.on_hook(&id(1), &raw(event), &Stub, 3_000);
        assert_eq!(outcome, HookOutcome::Ignored, "{event}");
    }
    assert_eq!(state(&sessions), failed);
}

#[test]
fn neg_on_hook_ignores_an_agent_the_table_does_not_know() {
    let sessions = table();
    for event in ["Stop", "PermissionRequest", "PostToolUse"] {
        let outcome = sessions.on_hook(&id(9), &raw(event), &Stub, 2_000);
        assert_eq!(outcome, HookOutcome::Ignored, "{event}");
    }
    assert_eq!(state(&sessions), AgentState::started(1_000));
}

#[test]
fn neg_on_hook_ignores_an_event_the_runtime_does_not_map() {
    let sessions = table();
    for event in ["PostToolUse", "PreCompact", "Bogus"] {
        let outcome = sessions.on_hook(&id(1), &raw(event), &Stub, 2_000);
        assert_eq!(outcome, HookOutcome::Ignored, "{event}");
    }
    // Nothing was applied: not the reason, not the time.
    assert_eq!(state(&sessions), AgentState::started(1_000));
}
