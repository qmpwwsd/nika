//! One agent the host started, as the table keeps it: who it is, how it is doing and the secrets
//! that prove it. No I/O: the process ids come in as values.

use nika_kernel::ids::{AgentId, AgentName, AgentToken, HookToken, ModelId, ProjectKey, SessionId};
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::{AgentRow, AgentStatus};

use crate::features::sessions::domain::status::AgentState;
use crate::shared::caller::AgentRole;

/// An agent in the table.
///
/// The host makes the record before it starts the agent's process, so `process` is `None` until
/// the process exists. The two tokens live only here and in the agent's environment: never in a
/// log, an argv or a file.
#[derive(Debug, Clone)]
pub(crate) struct AgentRecord {
    /// The id the host gave the agent.
    pub(crate) id: AgentId,
    /// The project the agent belongs to.
    pub(crate) project: ProjectKey,
    /// The agent's name, unique among the live agents of its project.
    pub(crate) name: AgentName,
    /// The model the agent runs.
    pub(crate) model: ModelId,
    /// The part the agent plays.
    pub(crate) role: AgentRole,
    /// The Claude session the agent runs in. The session list reads it, and E5 will check the
    /// hooks' session ids against it (spec 3.7, 4.3 S6).
    pub(crate) session: SessionId,
    /// The agent's root process and when it started; `None` before the process exists.
    pub(crate) process: Option<(u32, ProcStart)>,
    /// The secret the agent sends to the host in `hello`.
    pub(crate) agent_token: AgentToken,
    /// The secret the agent's hooks send with each event.
    pub(crate) hook_token: HookToken,
    /// How the agent is doing.
    pub(crate) state: AgentState,
}

impl AgentRecord {
    /// Whether the agent still runs: it is Working or Waiting.
    pub(crate) const fn is_live(&self) -> bool {
        matches!(
            self.state.status,
            AgentStatus::Working | AgentStatus::Waiting
        )
    }

    /// The agent as `status` lists it.
    pub(crate) fn row(&self) -> AgentRow {
        AgentRow {
            id: self.id.clone(),
            project: self.project.clone(),
            name: self.name.clone(),
            model: self.model.clone(),
            status: self.state.status,
            reason: self.state.reason.wire(),
            since: self.state.since_ms,
        }
    }
}

/// An agent the host owns and the Claude session it runs in, as the session list takes it.
#[derive(Debug, Clone)]
pub(crate) struct OwnedSession {
    /// The agent as `status` lists it.
    pub(crate) row: AgentRow,
    /// The session the agent was started in.
    pub(crate) session: SessionId,
    /// The agent's screen asks the user something before the first hook of the agent: it is
    /// Working for the reason it started with, and the last facts of its screen say so. `false`
    /// when the screen is unknown or unavailable.
    pub(crate) needs_you: bool,
    /// The terminals of the user's attached to the agent now.
    pub(crate) terminals: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::sessions::domain::status::StatusReason;

    /// A record of a started agent, with synthetic ids and secrets made at run time.
    fn record() -> AgentRecord {
        AgentRecord {
            id: AgentId::from_bytes([0x11; 8]),
            project: ProjectKey::parse("2222222222222222").unwrap(),
            name: AgentName::parse("demo").unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            role: AgentRole::Agent,
            session: SessionId::from_random([0x33; 16]),
            process: None,
            agent_token: AgentToken::from_bytes([0x44; 32]),
            hook_token: HookToken::from_bytes([0x55; 32]),
            state: AgentState::started(1_000),
        }
    }

    #[test]
    fn pos_working_and_waiting_agents_are_live() {
        for status in [AgentStatus::Working, AgentStatus::Waiting] {
            let mut agent = record();
            agent.state.status = status;
            assert!(agent.is_live(), "{status:?}");
        }
    }

    #[test]
    fn neg_ended_and_failed_agents_are_not_live() {
        for status in [AgentStatus::Ended, AgentStatus::Failed] {
            let mut agent = record();
            agent.state.status = status;
            assert!(!agent.is_live(), "{status:?}");
        }
    }

    #[test]
    fn pos_the_row_carries_the_state_in_wire_words() {
        let mut agent = record();
        agent.state.status = AgentStatus::Failed;
        agent.state.reason = StatusReason::Exit(Some(3));
        agent.state.since_ms = 2_000;
        let row = agent.row();
        assert_eq!(row.id, agent.id);
        assert_eq!(row.project, agent.project);
        assert_eq!(row.name, agent.name);
        assert_eq!(row.model, agent.model);
        assert_eq!(row.status, AgentStatus::Failed);
        assert_eq!(row.reason, "exit:3");
        assert_eq!(row.since, 2_000);
    }

    #[test]
    fn neg_the_debug_text_of_a_record_holds_no_secret() {
        let text = format!("{:?}", record());
        assert!(!text.contains(AgentToken::from_bytes([0x44; 32]).as_str()));
        assert!(!text.contains(HookToken::from_bytes([0x55; 32]).as_str()));
    }
}
