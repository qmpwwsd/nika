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
mod tests;
