//! The sessions of the host's agents, as the session list takes them.

use nika_kernel::ids::AgentId;
use nika_kernel::proto::AgentStatus;

use crate::features::sessions::app::Sessions;
use crate::features::sessions::domain::agent::OwnedSession;
use crate::features::sessions::domain::status::StatusReason;

impl Sessions {
    /// Every agent the host started with the Claude session it was started in, ended and failed
    /// ones included, and whether it waits at a dialog before its first hook. It never waits for
    /// a screen's model.
    pub(crate) fn owned(&self) -> Vec<OwnedSession> {
        // The table's lock ends with this statement: no terminal is asked under it.
        let agents: Vec<(OwnedSession, bool)> = self
            .slots()
            .iter()
            .map(|slot| {
                let record = &slot.record;
                let at_start = record.state.status == AgentStatus::Working
                    && record.state.reason == StatusReason::Start;
                let owned = OwnedSession {
                    row: record.row(),
                    session: record.session.clone(),
                    needs_you: false,
                };
                (owned, at_start)
            })
            .collect();
        agents
            .into_iter()
            .map(|(mut owned, at_start)| {
                owned.needs_you = at_start && self.screen_asks(&owned.row.id);
                owned
            })
            .collect()
    }

    /// Whether the last facts of the screen of the agent `id` ask the user something.
    fn screen_asks(&self, id: &AgentId) -> bool {
        let facts = self.terminal(id).and_then(|terminal| terminal.last_facts());
        facts.is_some_and(|facts| facts.needs_you)
    }
}

#[cfg(test)]
mod tests;
