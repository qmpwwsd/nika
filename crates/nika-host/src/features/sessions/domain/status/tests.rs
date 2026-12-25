use super::*;

/// A live state of `status` that the start gave, since 100.
fn live(status: AgentStatus) -> AgentState {
    AgentState {
        status,
        reason: StatusReason::Start,
        session_ended: false,
        since_ms: 100,
    }
}

/// The state that `event` makes of `state` at 200, hook-driven when it names `hook`.
fn step(state: &AgentState, event: AgentEvent, hook: Option<&'static str>) -> AgentState {
    next_state(state, &event, hook, 200)
}

/// Every event, as each kind of hook or exit makes it.
fn every_event() -> [(AgentEvent, Option<&'static str>); 10] {
    [
        (AgentEvent::PromptSubmitted, Some("UserPromptSubmit")),
        (AgentEvent::ToolStarted, Some("PreToolUse")),
        (AgentEvent::Stopped { background: false }, Some("Stop")),
        (AgentEvent::Stopped { background: true }, Some("Stop")),
        (AgentEvent::StopFailed, Some("StopFailure")),
        (AgentEvent::IdlePrompt, Some("Notification")),
        (AgentEvent::PermissionAsked, Some("PermissionRequest")),
        (AgentEvent::SessionEnded, Some("SessionEnd")),
        (AgentEvent::Exited { code: Some(0) }, None),
        (AgentEvent::SpawnFailed, None),
    ]
}

#[test]
fn pos_a_started_agent_is_working_since_the_start() {
    let state = AgentState::started(500);
    assert_eq!(state.status, AgentStatus::Working);
    assert_eq!(state.reason.wire(), "start");
    assert!(!state.session_ended);
    assert_eq!(state.since_ms, 500);
}

#[test]
fn pos_the_reasons_have_their_wire_forms() {
    for (reason, wire) in [
        (StatusReason::Start, "start"),
        (StatusReason::Hook("Stop"), "hook:Stop"),
        (StatusReason::Hook("PreToolUse"), "hook:PreToolUse"),
        (StatusReason::Exit(Some(0)), "exit:0"),
        (StatusReason::Exit(Some(3)), "exit:3"),
        (StatusReason::Exit(Some(-1)), "exit:-1"),
        (StatusReason::Exit(None), "exit:signal"),
        (StatusReason::SpawnError, "spawn-error"),
    ] {
        assert_eq!(reason.wire(), wire, "{reason:?}");
    }
}

#[test]
fn pos_prompt_submitted_or_tool_started_is_working() {
    for (event, hook) in [
        (AgentEvent::PromptSubmitted, "UserPromptSubmit"),
        (AgentEvent::ToolStarted, "PreToolUse"),
    ] {
        let s = step(&live(AgentStatus::Waiting), event, Some(hook));
        assert_eq!(s.status, AgentStatus::Working, "{event:?}");
        assert_eq!(s.reason.wire(), format!("hook:{hook}"), "{event:?}");
        assert_eq!(s.since_ms, 200, "{event:?}");
    }
}

#[test]
fn pos_stop_without_background_tasks_is_waiting() {
    let s = step(
        &live(AgentStatus::Working),
        AgentEvent::Stopped { background: false },
        Some("Stop"),
    );
    assert_eq!(s.status, AgentStatus::Waiting);
    assert_eq!(s.reason.wire(), "hook:Stop");
    assert_eq!(s.since_ms, 200);
}

#[test]
fn pos_stop_with_background_tasks_stays_working() {
    // Ported from 0.x: a `shell` status reads as Working.
    let s = step(
        &live(AgentStatus::Working),
        AgentEvent::Stopped { background: true },
        Some("Stop"),
    );
    assert_eq!(s.status, AgentStatus::Working);
    assert_eq!(s.reason.wire(), "hook:Stop");
    assert_eq!(s.since_ms, 100, "the status did not change");
    // A turn that ended while it waited, with tasks still running, is working again.
    let s = step(
        &live(AgentStatus::Waiting),
        AgentEvent::Stopped { background: true },
        Some("Stop"),
    );
    assert_eq!((s.status, s.since_ms), (AgentStatus::Working, 200));
}

#[test]
fn pos_idle_prompt_notification_is_waiting() {
    let s = step(
        &live(AgentStatus::Working),
        AgentEvent::IdlePrompt,
        Some("Notification"),
    );
    assert_eq!(s.status, AgentStatus::Waiting);
    assert_eq!(s.reason.wire(), "hook:Notification");
    assert_eq!(s.since_ms, 200);
}

#[test]
fn pos_stop_failure_keeps_waiting_with_its_reason() {
    for from in [AgentStatus::Working, AgentStatus::Waiting] {
        let s = step(&live(from), AgentEvent::StopFailed, Some("StopFailure"));
        assert_eq!(
            (s.status, s.reason.wire()),
            (AgentStatus::Waiting, "hook:StopFailure".into()),
            "{from:?}"
        );
    }
}

#[test]
fn pos_exit_0_is_ended() {
    for from in [AgentStatus::Working, AgentStatus::Waiting] {
        let s = step(&live(from), AgentEvent::Exited { code: Some(0) }, None);
        assert_eq!(s.status, AgentStatus::Ended, "{from:?}");
        assert_eq!(s.reason.wire(), "exit:0", "{from:?}");
        assert_eq!(s.since_ms, 200, "{from:?}");
    }
}

#[test]
fn pos_any_exit_after_session_end_is_ended() {
    for code in [Some(1), Some(-1), Some(137), None] {
        let ended = step(
            &live(AgentStatus::Working),
            AgentEvent::SessionEnded,
            Some("SessionEnd"),
        );
        let s = step(&ended, AgentEvent::Exited { code }, None);
        assert_eq!(s.status, AgentStatus::Ended, "{code:?}");
        assert_eq!(s.reason, StatusReason::Exit(code), "{code:?}");
    }
}

#[test]
fn pos_a_session_that_ended_leaves_a_live_agent_free_to_move() {
    // `/clear` ends the session and starts another in the same process.
    let ended = step(
        &live(AgentStatus::Waiting),
        AgentEvent::SessionEnded,
        Some("SessionEnd"),
    );
    let s = step(
        &ended,
        AgentEvent::PromptSubmitted,
        Some("UserPromptSubmit"),
    );
    assert_eq!(s.status, AgentStatus::Working);
    assert!(s.session_ended, "the mark stays, so a later exit is an end");
}

#[test]
fn neg_session_end_alone_ends_nothing() {
    for from in [AgentStatus::Working, AgentStatus::Waiting] {
        let before = live(from);
        let s = step(&before, AgentEvent::SessionEnded, Some("SessionEnd"));
        assert_eq!(s.status, from);
        assert!(s.session_ended);
        assert_eq!(s.reason, before.reason);
        assert_eq!(s.since_ms, before.since_ms);
    }
}

#[test]
fn neg_nonzero_exit_before_session_end_is_failed() {
    let s = step(
        &live(AgentStatus::Working),
        AgentEvent::Exited { code: Some(3) },
        None,
    );
    assert_eq!(s.status, AgentStatus::Failed);
    assert_eq!(s.reason.wire(), "exit:3");
    assert_eq!(s.since_ms, 200);
    let s = step(
        &live(AgentStatus::Waiting),
        AgentEvent::Exited { code: None },
        None,
    );
    assert_eq!(
        (s.status, s.reason.wire()),
        (AgentStatus::Failed, "exit:signal".into())
    );
}

#[test]
fn neg_spawn_error_is_failed() {
    let s = step(&live(AgentStatus::Working), AgentEvent::SpawnFailed, None);
    assert_eq!(s.status, AgentStatus::Failed);
    assert_eq!(s.reason.wire(), "spawn-error");
    assert_eq!(s.since_ms, 200);
}

#[test]
fn neg_events_after_ended_or_failed_change_nothing() {
    for terminal in [AgentStatus::Ended, AgentStatus::Failed] {
        let before = AgentState {
            status: terminal,
            reason: StatusReason::Exit(Some(2)),
            session_ended: false,
            since_ms: 150,
        };
        for (event, hook) in every_event() {
            assert_eq!(step(&before, event, hook), before, "{terminal:?} {event:?}");
        }
    }
}

#[test]
fn neg_permission_asked_changes_no_status_in_e1() {
    // "Needs you" is E5: until then the event moves nothing, reason included.
    for from in [AgentStatus::Working, AgentStatus::Waiting] {
        let before = live(from);
        let s = step(
            &before,
            AgentEvent::PermissionAsked,
            Some("PermissionRequest"),
        );
        assert_eq!(s, before, "{from:?}");
    }
}

#[test]
fn neg_a_hook_event_with_no_name_keeps_the_reason() {
    let before = live(AgentStatus::Waiting);
    let s = step(&before, AgentEvent::ToolStarted, None);
    assert_eq!(s.status, AgentStatus::Working);
    assert_eq!(s.reason, StatusReason::Start);
}

#[test]
fn pos_reason_follows_each_event_but_since_changes_only_with_the_status() {
    let start = AgentState::started(100);
    let tool = next_state(&start, &AgentEvent::ToolStarted, Some("PreToolUse"), 200);
    assert_eq!(tool.status, AgentStatus::Working);
    assert_eq!(tool.reason.wire(), "hook:PreToolUse");
    assert_eq!(tool.since_ms, 100, "working to working: since stays");

    let stop = next_state(
        &tool,
        &AgentEvent::Stopped { background: false },
        Some("Stop"),
        300,
    );
    assert_eq!((stop.status, stop.since_ms), (AgentStatus::Waiting, 300));
    assert_eq!(stop.reason.wire(), "hook:Stop");

    let idle = next_state(&stop, &AgentEvent::IdlePrompt, Some("Notification"), 400);
    assert_eq!(idle.status, AgentStatus::Waiting);
    assert_eq!(idle.reason.wire(), "hook:Notification");
    assert_eq!(idle.since_ms, 300, "waiting to waiting: since stays");
}
