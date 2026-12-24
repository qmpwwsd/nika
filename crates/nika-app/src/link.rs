//! The shell's door to the host. This part has none: every call is refused.

use nika_kernel::error::{ErrorBody, ErrorCode};
use serde_json::Value;

use crate::commands::refusal;

/// What answers the page's `host_call`.
pub(crate) trait HostLink: Send + Sync {
    /// Sends `op` and waits for its answer.
    fn call(&self, op: &str, args: Value) -> Result<Value, ErrorBody>;
}

/// No host: this part of the app cannot start one or read nika's folders.
pub(crate) struct NoHost;

impl HostLink for NoHost {
    fn call(&self, _op: &str, _args: Value) -> Result<Value, ErrorBody> {
        Err(refusal(ErrorCode::Unavailable, Some("no-host")))
    }
}

#[cfg(test)]
mod tests {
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
}
