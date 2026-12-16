//! Who a request comes from. Plain values with no I/O: the `identity` stage of the `sessions`
//! feature decides which one a connection is, and the `sessions` facade re-exports both types.

use nika_kernel::ids::AgentId;
use nika_kernel::proto::CallerKind;

/// The part an agent plays in its project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "E1.2 knows only the user; E1.3 and E1.4 decide the agent callers"
)]
pub(crate) enum AgentRole {
    /// A project's main orchestrator.
    Orchestrator,
    /// An orchestrator started by an orchestrator.
    SubOrchestrator,
    /// An agent that does the work.
    Agent,
}

/// The caller of a connection, as the host decided it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "E1.2 knows only the user; E1.3 and E1.4 decide the other callers"
)]
pub(crate) enum Caller {
    /// The user, at a terminal.
    User,
    /// The desktop app, once the host has checked its executable.
    VerifiedApp,
    /// An agent the host started.
    Agent {
        /// The id the host gave the agent.
        id: AgentId,
        /// Its role.
        role: AgentRole,
    },
    /// A Claude Code hook of an agent the host started.
    Hook {
        /// The agent the hook belongs to.
        agent: AgentId,
    },
    /// An agent the host did not start.
    OutsideAgent,
}

impl Caller {
    /// The kind a client is told about itself in the reply to `hello`.
    pub(crate) const fn kind(&self) -> CallerKind {
        match self {
            Self::User | Self::VerifiedApp => CallerKind::User,
            Self::Agent { role, .. } => match role {
                AgentRole::Orchestrator => CallerKind::Orchestrator,
                AgentRole::SubOrchestrator => CallerKind::SubOrchestrator,
                AgentRole::Agent => CallerKind::Agent,
            },
            Self::Hook { .. } => CallerKind::Agent,
            Self::OutsideAgent => CallerKind::OutsideAgent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(role: AgentRole) -> Caller {
        Caller::Agent {
            id: AgentId::from_bytes([0x11; 8]),
            role,
        }
    }

    #[test]
    fn pos_every_caller_has_the_kind_a_client_is_told() {
        let hook = Caller::Hook {
            agent: AgentId::from_bytes([0x11; 8]),
        };
        for (caller, kind) in [
            (Caller::User, CallerKind::User),
            (Caller::VerifiedApp, CallerKind::User),
            (agent(AgentRole::Orchestrator), CallerKind::Orchestrator),
            (
                agent(AgentRole::SubOrchestrator),
                CallerKind::SubOrchestrator,
            ),
            (agent(AgentRole::Agent), CallerKind::Agent),
            (hook, CallerKind::Agent),
            (Caller::OutsideAgent, CallerKind::OutsideAgent),
        ] {
            assert_eq!(caller.kind(), kind, "{caller:?}");
        }
    }

    #[test]
    fn neg_an_agent_is_never_told_it_is_the_user() {
        for role in [
            AgentRole::Orchestrator,
            AgentRole::SubOrchestrator,
            AgentRole::Agent,
        ] {
            assert_ne!(agent(role).kind(), CallerKind::User, "{role:?}");
        }
        assert_ne!(Caller::OutsideAgent.kind(), CallerKind::User);
    }
}
