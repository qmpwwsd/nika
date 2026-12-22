//! Who a request comes from. Plain values with no I/O: the `identity` stage of the `sessions`
//! feature decides which one a connection is, and the `sessions` facade re-exports both types.

use nika_kernel::ids::AgentId;
use nika_kernel::proto::CallerKind;

/// The part an agent plays in its project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentRole {
    /// A project's main orchestrator.
    #[allow(
        dead_code,
        reason = "`agent.spawn` starts plain agents only in E1; E6 (orchestrate, design-draft:637) makes the orchestrator role and removes this allow, and only tests make it until then"
    )]
    Orchestrator,
    /// An orchestrator started by an orchestrator.
    #[allow(
        dead_code,
        reason = "`agent.spawn` starts plain agents only in E1; E6 (orchestrate, design-draft:637) makes the sub-orchestrator role and removes this allow, and only tests make it until then"
    )]
    SubOrchestrator,
    /// An agent that does the work.
    Agent,
}

/// The caller of a connection, as the host decided it.
#[derive(Debug, Clone, PartialEq, Eq)]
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

    /// A word for the log: more exact than [`kind`](Self::kind), which tells a hook from its agent
    /// and the app from the user to nobody.
    pub(crate) const fn log_name(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::VerifiedApp => "app",
            Self::Agent { role, .. } => match role {
                AgentRole::Orchestrator => "orchestrator",
                AgentRole::SubOrchestrator => "sub-orchestrator",
                AgentRole::Agent => "agent",
            },
            Self::Hook { .. } => "hook",
            Self::OutsideAgent => "outside-agent",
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
    fn pos_every_caller_has_its_own_word_for_the_log() {
        let hook = Caller::Hook {
            agent: AgentId::from_bytes([0x11; 8]),
        };
        let words = [
            (Caller::User, "user"),
            (Caller::VerifiedApp, "app"),
            (agent(AgentRole::Orchestrator), "orchestrator"),
            (agent(AgentRole::SubOrchestrator), "sub-orchestrator"),
            (agent(AgentRole::Agent), "agent"),
            (hook, "hook"),
            (Caller::OutsideAgent, "outside-agent"),
        ];
        for (caller, word) in &words {
            assert_eq!(caller.log_name(), *word, "{caller:?}");
        }
        // No two callers share one, and each is safe as it stands in a line.
        let seen: std::collections::HashSet<&str> = words.iter().map(|(_, word)| *word).collect();
        assert_eq!(seen.len(), words.len());
        assert!(
            seen.iter()
                .all(|word| word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'))
        );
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
