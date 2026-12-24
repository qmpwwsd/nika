//! The state of a row, from the host's word for its own agent and else the registry's.

use nika_kernel::proto::AgentStatus;
use nika_kernel::view::RowState;

use super::{ATTENTION_MAX, Found, text};

/// The attention text of an agent that asks at a dialog before its first hook.
pub(crate) const START_DIALOG: &str = "Claude asks a question in its terminal";

/// An owned agent's state is the host's; it needs the user while it asks at a start dialog, and
/// else it is unseen while no file of Claude's shows it. An outside session's, and that of an
/// agent that runs again, is the registry's word.
pub(super) fn state_of(pane: &Found<'_>, one: &Found<'_>) -> RowState {
    if let Some(owned) = pane.owned.filter(|_| !pane.resumed()) {
        return match owned.row.status {
            AgentStatus::Ended | AgentStatus::Failed => RowState::Ended,
            _ if owned.needs_you => RowState::Attention,
            _ if one.live.is_none() && one.seen.is_none() => RowState::Unseen,
            AgentStatus::Working => RowState::Working,
            AgentStatus::Waiting => RowState::Waiting,
        };
    }
    let Some(live) = one.live else {
        return RowState::Ended;
    };
    match text(live.status.as_deref(), ATTENTION_MAX).as_deref() {
        Some("busy" | "shell") => RowState::Working,
        Some("idle") => RowState::Waiting,
        _ => RowState::Attention,
    }
}

/// What a row in `state` says it waits for: the start dialog of an agent of `pane`, else the
/// registry's word of `one`. `None` for a row that needs nobody.
pub(super) fn attention_of(state: RowState, pane: &Found<'_>, one: &Found<'_>) -> Option<String> {
    if state != RowState::Attention {
        return None;
    }
    // Only an agent that is still Working can ask: one that runs again has ended.
    if pane.owned.is_some_and(|owned| owned.needs_you) {
        return Some(START_DIALOG.to_owned());
    }
    text(one.live?.status.as_deref(), ATTENTION_MAX)
}

#[cfg(test)]
mod tests;
