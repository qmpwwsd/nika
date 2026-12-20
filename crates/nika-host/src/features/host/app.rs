//! What the host answers about itself: the use cases behind its own ops, and the order in which it
//! hardens its process and listens.

use std::sync::Arc;

use nika_kernel::error::ErrorBody;
use nika_kernel::ids::{AgentName, ProjectKey};
use nika_kernel::proto::{HelloReply, HostInfo, Proto, StatusData};
use serde_json::Value;

use crate::features::host::domain::{self, Hardening, HardeningError, ShutdownArgs};
use crate::features::sessions::{Caller, Sessions};

/// Hardens the host and only then runs `listen`, which is what binds its listener (S3): a host
/// that cannot be hardened never listens.
///
/// # Errors
///
/// The error of the hardening, and then `listen` has not run; else what `listen` gives.
pub(crate) fn harden_then<T, E: From<HardeningError>>(
    hardening: &dyn Hardening,
    listen: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    hardening.apply()?;
    listen()
}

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

    /// The reply to the `hello` of `caller`; `agent` is the project and name of the agent the
    /// caller is, or is the hook of.
    pub(crate) fn hello(
        &self,
        caller: &Caller,
        agent: Option<(ProjectKey, AgentName)>,
    ) -> HelloReply {
        domain::hello_reply(&self.info, self.proto, caller.kind(), agent)
    }

    /// The agents `caller` may see.
    pub(crate) fn status(&self, caller: &Caller) -> StatusData {
        domain::status_reply(self.sessions.rows(caller))
    }

    /// The reply to `shutdown`, which `caps` lets only the verified app ask. The server stops the
    /// host once it has sent a reply that allows it. `end_agents` has no effect yet: there is no
    /// agent table, and E1.4 wires it.
    pub(crate) fn shutdown(&self, args: ShutdownArgs) -> Result<Value, ErrorBody> {
        domain::shutdown_reply(self.sessions.agent_count(), args)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io;

    use nika_kernel::proto::{CallerKind, PROTO};
    use serde_json::json;

    use super::*;

    /// Records that it was applied and answers `result`.
    struct Recording<'a> {
        calls: &'a RefCell<Vec<&'static str>>,
        result: Result<(), HardeningError>,
    }

    impl Hardening for Recording<'_> {
        fn apply(&self) -> Result<(), HardeningError> {
            self.calls.borrow_mut().push("harden");
            self.result
        }

        fn policy(&self) -> &'static str {
            "recording"
        }
    }

    /// Runs [`harden_then`] with a port that answers `result` and a listener that records itself,
    /// and gives the calls made and the outcome.
    fn run_both(
        result: Result<(), HardeningError>,
    ) -> (Vec<&'static str>, Result<(), HardeningError>) {
        let calls = RefCell::new(Vec::new());
        let hardening = Recording {
            calls: &calls,
            result,
        };
        let outcome = harden_then(&hardening, || {
            calls.borrow_mut().push("bind");
            Ok(())
        });
        (calls.into_inner(), outcome)
    }

    #[test]
    fn pos_hardening_runs_before_the_listener_binds() {
        let (calls, outcome) = run_both(Ok(()));
        assert_eq!(calls, ["harden", "bind"]);
        assert_eq!(outcome, Ok(()));
    }

    #[test]
    fn neg_hardening_error_stops_the_host_before_bind() {
        let refused = HardeningError {
            kind: io::ErrorKind::PermissionDenied,
            code: Some(5),
        };
        let (calls, outcome) = run_both(Err(refused));
        assert_eq!(calls, ["harden"]);
        assert_eq!(outcome, Err(refused));
    }

    fn service() -> HostService {
        let info = HostInfo {
            version: "1.0.0-dev.1".to_owned(),
            pid: 4242,
        };
        HostService::new(info, Arc::new(Sessions::new()), PROTO)
    }

    #[test]
    fn pos_hello_tells_the_user_what_the_host_is() {
        let reply = service().hello(&Caller::User, None);
        assert_eq!(reply.host.pid, 4242);
        assert_eq!(reply.caller.kind, CallerKind::User);
        assert_eq!((reply.caller.project, reply.caller.name), (None, None));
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
