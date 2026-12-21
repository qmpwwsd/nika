//! How an agent is doing (spec 3.7): the pure machine that turns what happened to an agent, a hook
//! of Claude or the end of its process, into its status and the reason for it.
//!
//! The status is the kernel's [`AgentStatus`]. This module adds the reason, the events that move
//! it and the one function that does the moving. It reads no clock: the caller gives the time.

use nika_kernel::proto::AgentStatus;

/// Why an agent is in its status. It reads on the wire as `start`, `hook:<Event>`, `exit:<code>`
/// (`exit:signal` when the process left no code) or `spawn-error`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StatusReason {
    /// The host has started the agent and no event has come yet.
    #[allow(
        dead_code,
        reason = "only `AgentState::started` makes it, which Task 6 of E1.4 calls when it starts an agent"
    )]
    Start,
    /// A hook of Claude moved it. The text is Claude's name for the event.
    Hook(&'static str),
    /// The agent's process ended, with this code or with none (a signal).
    Exit(Option<i32>),
    /// The host could not start the agent's process.
    SpawnError,
}

impl StatusReason {
    /// The reason as the wire and the log write it.
    pub(crate) fn wire(&self) -> String {
        match self {
            Self::Start => "start".to_owned(),
            Self::Hook(event) => format!("hook:{event}"),
            Self::Exit(Some(code)) => format!("exit:{code}"),
            Self::Exit(None) => "exit:signal".to_owned(),
            Self::SpawnError => "spawn-error".to_owned(),
        }
    }
}

/// What happened to an agent.
///
/// The first seven come from Claude's hooks, which name the event they came from; `Exited` and
/// `SpawnFailed` come from the agent's process and carry no hook name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "Task 7 of E1.4 makes the hook events and Task 6 the exit and the spawn error; only the tests make them yet"
)]
pub(crate) enum AgentEvent {
    /// The user, or an agent, sent a prompt (`UserPromptSubmit`).
    PromptSubmitted,
    /// Claude is about to run a tool (`PreToolUse`).
    ToolStarted,
    /// A turn is over (`Stop`). `background` is whether background tasks still run.
    Stopped {
        /// Whether `background_tasks` of the event is not empty.
        background: bool,
    },
    /// A turn ended with an error (`StopFailure`).
    StopFailed,
    /// Claude waits for input (`Notification` of type `idle_prompt`).
    IdlePrompt,
    /// Claude asks for a permission (`PermissionRequest`). E5 gives it a status of its own.
    PermissionAsked,
    /// Claude's session ended (`SessionEnd`); the process may still run.
    SessionEnded,
    /// The agent's process ended.
    Exited {
        /// Its exit code, or `None` when a signal ended it.
        code: Option<i32>,
    },
    /// The host could not start the process.
    SpawnFailed,
}

/// An agent's status, why, whether its Claude session has ended, and since when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentState {
    /// How the agent is doing.
    pub(crate) status: AgentStatus,
    /// Why it is in that status.
    pub(crate) reason: StatusReason,
    /// Whether a `SessionEnd` came. It does not end the agent, but it makes any exit an end and
    /// not a failure.
    pub(crate) session_ended: bool,
    /// When the status last changed, in Unix milliseconds.
    pub(crate) since_ms: u64,
}

impl AgentState {
    /// The state of an agent the host has just started: working, from `now_ms`.
    #[allow(
        dead_code,
        reason = "Task 6 of E1.4 gives it to the record of each agent it starts"
    )]
    pub(crate) const fn started(now_ms: u64) -> Self {
        Self {
            status: AgentStatus::Working,
            reason: StatusReason::Start,
            session_ended: false,
            since_ms: now_ms,
        }
    }
}

/// The state `state` becomes when `event` happens at `now_ms`.
///
/// `hook` is Claude's name for the event when a hook brought it, and `None` for an exit or a spawn
/// error. The rules are those of spec 3.7:
///
/// - A prompt or a tool starting is Working. A `Stop` is Waiting, or stays Working while
///   background tasks run. A `StopFailure` and an idle prompt are Waiting.
/// - A permission request moves nothing in E1 ("needs you" is E5), and `SessionEnd` only marks the
///   state: it ends nothing by itself.
/// - The process ending is Ended with code 0 or after a `SessionEnd`, Failed otherwise. A spawn
///   error is Failed.
/// - Ended and Failed are final: nothing moves them.
///
/// The reason follows every event that maps to a status, also when the status stays the same;
/// `since_ms` moves only with the status. A hook event that comes with no name keeps the reason.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the signature of Ruling P5 takes the event by reference, like the state"
)]
pub(crate) fn next_state(
    state: &AgentState,
    event: &AgentEvent,
    hook: Option<&'static str>,
    now_ms: u64,
) -> AgentState {
    if matches!(state.status, AgentStatus::Ended | AgentStatus::Failed) {
        return state.clone();
    }
    let by_hook = hook.map(StatusReason::Hook);
    let (status, reason) = match *event {
        AgentEvent::PromptSubmitted
        | AgentEvent::ToolStarted
        | AgentEvent::Stopped { background: true } => (AgentStatus::Working, by_hook),
        AgentEvent::Stopped { background: false }
        | AgentEvent::StopFailed
        | AgentEvent::IdlePrompt => (AgentStatus::Waiting, by_hook),
        AgentEvent::PermissionAsked => return state.clone(),
        AgentEvent::SessionEnded => {
            return AgentState {
                session_ended: true,
                ..state.clone()
            };
        }
        AgentEvent::Exited { code } => {
            let ended = code == Some(0) || state.session_ended;
            let status = if ended {
                AgentStatus::Ended
            } else {
                AgentStatus::Failed
            };
            (status, Some(StatusReason::Exit(code)))
        }
        AgentEvent::SpawnFailed => (AgentStatus::Failed, Some(StatusReason::SpawnError)),
    };
    AgentState {
        status,
        reason: reason.unwrap_or_else(|| state.reason.clone()),
        session_ended: state.session_ended,
        since_ms: if status == state.status {
            state.since_ms
        } else {
            now_ms
        },
    }
}

#[cfg(test)]
mod tests {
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
}
