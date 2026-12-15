//! The names of the operations a client can ask of the host.

/// An operation of the channel, named on the wire by a dotted lowercase word such as
/// `agent.spawn`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpName {
    /// The first frame of a connection: both ends introduce themselves.
    Hello,
    /// A liveness check.
    Ping,
    /// What the host knows about itself.
    Status,
    /// Ask the host to stop.
    Shutdown,
    /// Start an agent.
    AgentSpawn,
    /// Hand a hook's event to the host.
    HookDeliver,
}

impl OpName {
    /// The op with exactly this wire name, or `None` (a name is matched as given: no case folding
    /// and no trimming).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "hello" => Some(Self::Hello),
            "ping" => Some(Self::Ping),
            "status" => Some(Self::Status),
            "shutdown" => Some(Self::Shutdown),
            "agent.spawn" => Some(Self::AgentSpawn),
            "hook.deliver" => Some(Self::HookDeliver),
            _ => None,
        }
    }

    /// The wire name, for example `hook.deliver`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hello => "hello",
            Self::Ping => "ping",
            Self::Status => "status",
            Self::Shutdown => "shutdown",
            Self::AgentSpawn => "agent.spawn",
            Self::HookDeliver => "hook.deliver",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [(OpName, &str); 6] = [
        (OpName::Hello, "hello"),
        (OpName::Ping, "ping"),
        (OpName::Status, "status"),
        (OpName::Shutdown, "shutdown"),
        (OpName::AgentSpawn, "agent.spawn"),
        (OpName::HookDeliver, "hook.deliver"),
    ];

    #[test]
    fn pos_op_names() {
        assert_eq!(OpName::parse("agent.spawn"), Some(OpName::AgentSpawn));
        assert_eq!(OpName::HookDeliver.as_str(), "hook.deliver");
    }

    #[test]
    fn pos_op_names_round_trip_every_op() {
        for (op, name) in ALL {
            assert_eq!(op.as_str(), name);
            assert_eq!(OpName::parse(name), Some(op));
        }
    }

    #[test]
    fn neg_unknown_op_name() {
        assert_eq!(OpName::parse("session.send"), None);
        assert_eq!(OpName::parse("Hello"), None);
    }

    #[test]
    fn neg_op_name_is_matched_exactly() {
        for s in [
            "",
            " hello",
            "hello ",
            "agent.spawn\n",
            "AGENT.SPAWN",
            "agent_spawn",
            "agent.",
        ] {
            assert_eq!(OpName::parse(s), None, "{s:?}");
        }
    }
}
