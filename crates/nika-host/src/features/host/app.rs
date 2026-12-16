//! What the host answers about itself: the use cases behind its own ops.

use std::sync::Arc;

use nika_kernel::error::ErrorBody;
use nika_kernel::proto::{HelloReply, HostInfo, Proto, StatusData};
use serde_json::Value;

use crate::features::host::domain::{self, ShutdownArgs};
use crate::features::sessions::{Caller, Sessions};

/// The host's view of itself and of the agents it runs.
pub(crate) struct HostService {
    info: HostInfo,
    sessions: Arc<Sessions>,
    proto: Proto,
}

impl HostService {
    /// A service for a host described by `info` that knows `sessions` and announces `proto`.
    pub(crate) const fn new(info: HostInfo, sessions: Arc<Sessions>, proto: Proto) -> Self {
        Self {
            info,
            sessions,
            proto,
        }
    }

    /// The reply to the `hello` of `caller`.
    pub(crate) fn hello(&self, caller: &Caller) -> HelloReply {
        domain::hello_reply(&self.info, self.proto, caller.kind())
    }

    /// The agents `caller` may see.
    pub(crate) fn status(&self, caller: &Caller) -> StatusData {
        domain::status_reply(self.sessions.rows(caller))
    }

    /// The reply to `shutdown`. `caps` refuses the op in E1.2, so no client reaches this yet;
    /// stopping the host on `shutdown` comes when an epic allows the op.
    pub(crate) fn shutdown(&self, args: ShutdownArgs) -> Result<Value, ErrorBody> {
        domain::shutdown_reply(self.sessions.agent_count(), args)
    }
}

#[cfg(test)]
mod tests {
    use nika_kernel::proto::{CallerKind, PROTO};
    use serde_json::json;

    use super::*;

    fn service() -> HostService {
        let info = HostInfo {
            version: "1.0.0-dev.1".to_owned(),
            pid: 4242,
        };
        HostService::new(info, Arc::new(Sessions::new()), PROTO)
    }

    #[test]
    fn pos_hello_tells_the_user_what_the_host_is() {
        let reply = service().hello(&Caller::User);
        assert_eq!(reply.host.pid, 4242);
        assert_eq!(reply.caller.kind, CallerKind::User);
    }

    #[test]
    fn pos_status_of_a_host_with_no_agents_is_empty() {
        assert_eq!(service().status(&Caller::User).agents, Vec::new());
    }

    #[test]
    fn pos_shutdown_of_a_host_with_no_agents_is_empty_either_way() {
        for end_agents in [false, true] {
            let reply = service().shutdown(ShutdownArgs { end_agents });
            assert_eq!(reply, Ok(json!({})), "{end_agents}");
        }
    }
}
