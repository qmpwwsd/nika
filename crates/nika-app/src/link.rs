//! The shell's door to the host: one road for calls, one for events, and a state the page can
//! show. The fakes build has no link to a host.

#[cfg(any(not(feature = "test-fakes"), test))]
mod events;
#[cfg(any(not(feature = "test-fakes"), test))]
mod live;
#[cfg(any(not(feature = "test-fakes"), test))]
mod road;
mod state;

use nika_kernel::error::ErrorBody;
#[cfg(any(feature = "test-fakes", test))]
use nika_kernel::error::ErrorCode;
use serde_json::Value;

#[cfg(any(feature = "test-fakes", test))]
use crate::commands::refusal;
#[cfg(not(feature = "test-fakes"))]
pub(crate) use live::LiveLink;
#[cfg(not(feature = "test-fakes"))]
pub(crate) use road::Beside;
pub(crate) use state::LinkState;
#[cfg(any(not(feature = "test-fakes"), test))]
pub(crate) use state::PageEvent;

/// What answers the page's `host_call`, and knows where the link stands.
pub(crate) trait HostLink: Send + Sync {
    /// Sends `op` and waits for its answer.
    fn call(&self, op: &str, args: Value) -> Result<Value, ErrorBody>;

    /// Where the link stands.
    fn state(&self) -> LinkState;

    /// Ends a host of another protocol major, with its agents, and starts this install's.
    fn restart_host(&self) -> Result<(), ErrorBody>;

    /// Whether one connect, which starts nothing, finds no host. Any doubt is `false`.
    fn no_host(&self) -> bool {
        false
    }

    /// Greets a host of another major once more: the agents it has now. `None` when it is no
    /// longer a mismatch, or no greeting could tell.
    fn greet_again(&self) -> Option<u32> {
        match self.state() {
            LinkState::Mismatch { agents } => Some(agents),
            _ => None,
        }
    }

    /// Sends the page `shell.link` with the current state.
    fn tell(&self);
}

/// No host: the fakes build's page has its own.
#[cfg(any(feature = "test-fakes", test))]
pub(crate) struct NoHost;

#[cfg(any(feature = "test-fakes", test))]
impl HostLink for NoHost {
    fn call(&self, _op: &str, _args: Value) -> Result<Value, ErrorBody> {
        Err(refusal(ErrorCode::Unavailable, Some("no-host")))
    }

    fn state(&self) -> LinkState {
        LinkState::Offline {
            reason: "not-running",
        }
    }

    fn restart_host(&self) -> Result<(), ErrorBody> {
        Err(refusal(ErrorCode::Unavailable, Some("no-host")))
    }

    fn no_host(&self) -> bool {
        true
    }

    fn tell(&self) {}
}

#[cfg(test)]
mod no_host_tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn pos_no_host_says_why_it_refuses() {
        let refused = NoHost.call("ping", json!({}));
        let body = refused.err().map(|body| (body.code, body.reason));
        assert_eq!(
            body,
            Some((ErrorCode::Unavailable, Some("no-host".to_owned())))
        );
    }

    #[test]
    fn neg_no_host_answers_no_op() {
        for op in ["ping", "snapshot.get", "settings.set", "", "not-an-op"] {
            assert!(NoHost.call(op, json!(null)).is_err(), "{op:?}");
        }
    }

    #[test]
    fn neg_no_host_is_not_running_and_cannot_be_restarted() {
        let offline = LinkState::Offline {
            reason: "not-running",
        };
        assert_eq!(NoHost.state(), offline);
        let refused = NoHost.restart_host().map_err(|body| body.code);
        assert_eq!(refused, Err(ErrorCode::Unavailable));
    }
}

// Two attributes, so that clippy sees the module is a test's and lets it unwrap.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod tests;
