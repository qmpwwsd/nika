//! The replies of the host's own ops, as plain values with no I/O, and the port through which the
//! host hardens its own process.

use std::fmt;
use std::io;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::{AgentName, ProjectKey};
use nika_kernel::proto::{
    AgentRow, CallerKind, CallerView, HelloReply, HostInfo, Proto, StatusData,
};
use serde::Deserialize;
use serde_json::{Map, Value};

/// Keeps the other programs of the user out of the host process (S3). The host applies it before
/// it listens, and does not listen when it fails.
pub(crate) trait Hardening {
    /// Hardens this process.
    ///
    /// # Errors
    ///
    /// [`HardeningError`] when it cannot, and then the host must stop.
    fn apply(&self) -> Result<(), HardeningError>;

    /// The name of the policy this port applies, as a word for the log: `none` or
    /// `windows-dacl`. It does not harden anything.
    fn policy(&self) -> &'static str;
}

/// Why the host process could not be hardened: the kind of the error and its number, and no text
/// of the OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HardeningError {
    /// What kind of error it was.
    pub(crate) kind: io::ErrorKind,
    /// The number the OS gave, when there is one.
    pub(crate) code: Option<i32>,
}

impl fmt::Display for HardeningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the host process could not be hardened: {}", self.kind)?;
        match self.code {
            Some(code) => write!(f, " (code {code})"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for HardeningError {}

/// The arguments of `shutdown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShutdownArgs {
    /// Whether the host may end its agents to stop. Without it, a host that runs agents refuses.
    pub(crate) end_agents: bool,
}

impl ShutdownArgs {
    /// Reads the arguments of a `shutdown` request: exactly the object `{"end_agents": <bool>}`.
    /// A derived `Deserialize` would also take a one-element array, so the shape is checked first.
    pub(crate) fn parse(args: &Value) -> Option<Self> {
        if !args.is_object() {
            return None;
        }
        serde_json::from_value(args.clone()).ok()
    }
}

/// The reply to `hello`: the protocol the host speaks, the host and the caller it took the client
/// for, with the project and the name of the agent when the caller is one or is its hook.
pub(crate) fn hello_reply(
    host: &HostInfo,
    proto: Proto,
    caller: CallerKind,
    agent: Option<(ProjectKey, AgentName)>,
) -> HelloReply {
    let (project, name) = agent.unzip();
    HelloReply {
        proto,
        host: host.clone(),
        caller: CallerView {
            kind: caller,
            project,
            name,
        },
    }
}

/// The data of `ping`: nothing, as an object.
pub(crate) fn ping_reply() -> Value {
    Value::Object(Map::new())
}

/// The data of `status`: the agents the caller may see.
pub(crate) const fn status_reply(agents: Vec<AgentRow>) -> StatusData {
    StatusData { agents }
}

/// The reply to `shutdown` when `live_agents` agents run: `{}`, or `conflict` `not-idle` when
/// agents run and `args` does not allow ending them. Stopping the host is the host's own job,
/// after it has sent this reply.
pub(crate) fn shutdown_reply(live_agents: u32, args: ShutdownArgs) -> Result<Value, ErrorBody> {
    if live_agents > 0 && !args.end_agents {
        return Err(ErrorBody {
            code: ErrorCode::Conflict,
            reason: Some(ConflictReason::NotIdle.as_str().to_owned()),
            detail: None,
        });
    }
    Ok(Value::Object(Map::new()))
}

#[cfg(test)]
mod tests {
    use nika_kernel::ids::{AgentId, ModelId};
    use nika_kernel::proto::{AgentStatus, PROTO};
    use serde_json::{json, to_value};

    use super::*;

    fn host() -> HostInfo {
        HostInfo {
            version: "1.0.0-dev.1".to_owned(),
            pid: 4242,
        }
    }

    #[test]
    fn pos_the_hardening_error_names_the_kind_and_the_number_and_no_text_of_the_os() {
        let with = HardeningError {
            kind: io::ErrorKind::PermissionDenied,
            code: Some(5),
        };
        let without = HardeningError {
            kind: io::ErrorKind::PermissionDenied,
            code: None,
        };

        assert_eq!(
            with.to_string(),
            "the host process could not be hardened: permission denied (code 5)"
        );
        assert_eq!(
            without.to_string(),
            "the host process could not be hardened: permission denied"
        );
    }

    fn row() -> AgentRow {
        AgentRow {
            id: AgentId::from_bytes([0x11; 8]),
            project: ProjectKey::parse("2222222222222222").unwrap(),
            name: AgentName::parse("demo").unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            status: AgentStatus::Working,
            reason: "running".to_owned(),
            since: 1_765_800_000_000,
        }
    }

    #[test]
    fn pos_hello_reply_names_the_protocol_the_host_and_the_caller() {
        let reply = hello_reply(&host(), PROTO, CallerKind::User, None);
        assert_eq!(reply.proto, Proto(1, 0));
        assert_eq!(reply.host, host());
        assert_eq!(
            to_value(&reply).unwrap(),
            json!({
                "proto": [1, 0],
                "host": {"version": "1.0.0-dev.1", "pid": 4242},
                "caller": {"kind": "user"}
            })
        );
    }

    #[test]
    fn pos_hello_reply_announces_the_protocol_it_is_given() {
        let reply = hello_reply(&host(), Proto(2, 0), CallerKind::User, None);
        assert_eq!(reply.proto, Proto(2, 0));
    }

    #[test]
    fn pos_hello_reply_tells_an_agent_its_project_and_name() {
        let project = ProjectKey::parse("2222222222222222").unwrap();
        let name = AgentName::parse("demo").unwrap();
        let agent = Some((project.clone(), name.clone()));

        let reply = hello_reply(&host(), PROTO, CallerKind::Agent, agent);

        assert_eq!(reply.caller.kind, CallerKind::Agent);
        assert_eq!(reply.caller.project, Some(project));
        assert_eq!(reply.caller.name, Some(name));
    }

    #[test]
    fn neg_hello_reply_tells_an_agent_what_it_is_not_the_user() {
        let reply = hello_reply(&host(), PROTO, CallerKind::OutsideAgent, None);
        assert_eq!(reply.caller.kind, CallerKind::OutsideAgent);
        assert_eq!(reply.caller.project, None);
        assert_eq!(reply.caller.name, None);
    }

    #[test]
    fn pos_ping_reply_is_an_empty_object() {
        assert_eq!(ping_reply(), json!({}));
    }

    #[test]
    fn pos_status_reply_holds_the_agents_given() {
        assert_eq!(
            to_value(status_reply(Vec::new())).unwrap(),
            json!({"agents": []})
        );
        let data = status_reply(vec![row()]);
        assert_eq!(data.agents, [row()]);
    }

    #[test]
    fn pos_shutdown_with_no_agents_replies_empty_whatever_the_flag() {
        for end_agents in [false, true] {
            let args = ShutdownArgs { end_agents };
            assert_eq!(shutdown_reply(0, args), Ok(json!({})), "{end_agents}");
        }
    }

    #[test]
    fn pos_shutdown_that_may_end_agents_replies_empty_with_agents_running() {
        let args = ShutdownArgs { end_agents: true };
        assert_eq!(shutdown_reply(3, args), Ok(json!({})));
    }

    #[test]
    fn neg_shutdown_with_agents_running_and_no_leave_to_end_them_conflicts_not_idle() {
        let args = ShutdownArgs { end_agents: false };
        for live in [1, 5, u32::MAX] {
            assert_eq!(
                shutdown_reply(live, args),
                Err(ErrorBody {
                    code: ErrorCode::Conflict,
                    reason: Some("not-idle".to_owned()),
                    detail: None,
                }),
                "{live}"
            );
        }
    }

    #[test]
    fn pos_shutdown_arguments_read_one_flag() {
        let args = ShutdownArgs::parse(&json!({"end_agents": true}));
        assert_eq!(args, Some(ShutdownArgs { end_agents: true }));
    }

    #[test]
    fn neg_shutdown_arguments_of_another_shape_are_refused() {
        for args in [
            json!({}),
            json!({"end_agents": "yes"}),
            json!({"end_agents": 1}),
            json!({"end_agents": null}),
            json!({"end_agents": true, "force": true}),
            json!([true]),
            Value::Null,
        ] {
            assert_eq!(ShutdownArgs::parse(&args), None, "{args}");
        }
    }
}
