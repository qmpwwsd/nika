//! Who a request comes from, and what the host read about the process that asks. Plain values with
//! no I/O: the `identity` stage of the `sessions` feature decides which caller a connection is,
//! and the `sessions` facade re-exports the types. They are here because the server, which reads
//! the facts at the accept, may not name a feature.

use std::path::PathBuf;

use nika_kernel::ids::AgentId;
use nika_kernel::proc::ProcStart;
use nika_kernel::proto::CallerKind;

/// Where the walk up a process tree ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChainResult {
    /// It reached the top of the tree (pid 1 or 0) without meeting an agent.
    Root,
    /// It met the process of this agent.
    Agent(AgentId),
    /// It could not tell: a process could not be read, an id was reused during the walk, the
    /// tree is too deep or loops, or the walk reached the host without meeting an agent.
    Unresolved,
}

/// What the host read about the process on the other end of a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeerFacts {
    /// The process id of the client.
    pub(crate) pid: u32,
    /// Whether the process was there when the host looked.
    pub(crate) alive: bool,
    /// When the process started, if that could be read.
    pub(crate) start: Option<ProcStart>,
    /// When the host accepted the connection, on the same clock as `start`.
    pub(crate) accepted_at: ProcStart,
    /// Where the walk up its process tree ended.
    pub(crate) chain: ChainResult,
    /// Whether a claude that nika does not own is in that tree or on its terminal. Every E1
    /// adapter says `false`; E6 tells.
    pub(crate) outside_claude: bool,
    /// The program the process runs, if that could be read.
    pub(crate) exe: Option<PathBuf>,
}

impl PeerFacts {
    /// Nothing read of the client `pid` accepted at `at`: a client the identity rule refuses.
    pub(crate) const fn unread(pid: u32, at: ProcStart) -> Self {
        Self {
            pid,
            alive: false,
            start: None,
            accepted_at: at,
            chain: ChainResult::Unresolved,
            outside_claude: false,
            exe: None,
        }
    }
}

/// What the host knows of a client when it has just accepted its connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AcceptedView {
    /// The process id of the client.
    pub(crate) pid: u32,
    /// When the connection was accepted, on the clock of the process start times.
    pub(crate) at: ProcStart,
    /// When the process pinned at the accept started; `None` when that could not be read, and then
    /// nothing about the client is proven.
    pub(crate) start: Option<ProcStart>,
    /// The program the pinned process runs, if that could be read. Never read again by pid.
    pub(crate) exe: Option<PathBuf>,
}

/// The part an agent plays in its project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentRole {
    /// A project's main orchestrator.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "`agent.spawn` starts plain agents only; E6 (orchestrate, design-draft:637) makes the orchestrator role, and only tests make it until then"
        )
    )]
    Orchestrator,
    /// An orchestrator started by an orchestrator.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "`agent.spawn` starts plain agents only; E6 (orchestrate, design-draft:637) makes the sub-orchestrator role, and only tests make it until then"
        )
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
