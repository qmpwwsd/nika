//! `session.stop` on the wire: checks its arguments and maps them to the
//! [`ControlService`](crate::features::control::app::ControlService).

use std::sync::Arc;

use nika_kernel::error::ErrorBody;
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use serde_json::Value;

use super::args;
use super::keys::{agent, only};
use crate::features::control::app::ControlService;
use crate::shared::optable::OpTable;

/// Adds `session.stop` to `table`. The command line may ask it, so the peer is looked at again.
pub(super) fn register(table: OpTable, service: &Arc<ControlService>) -> OpTable {
    let service = Arc::clone(service);
    table.with_recheck(
        OpName::SessionStop,
        check,
        Box::new(move |ctx| service.stop(&stop_args(args(ctx)?)?)),
    )
}

fn check(args: &Value) -> Result<(), ErrorBody> {
    stop_args(args).map(drop)
}

/// The agent, from `args`; no error quotes anything of the request.
fn stop_args(args: &Value) -> Result<AgentId, ErrorBody> {
    agent(only(args, &["agent"], "must be an object of agent")?)
}

#[cfg(test)]
mod tests {
    use nika_kernel::error::ErrorCode;
    use serde_json::json;

    use super::*;

    #[test]
    fn pos_the_agent_is_the_only_argument() {
        let args = json!({"agent": "3333333333333333"});
        assert_eq!(check(&args), Ok(()));
        assert_eq!(stop_args(&args), Ok(AgentId::from_bytes([0x33; 8])));
    }

    #[test]
    fn neg_no_agent_a_wrong_one_or_another_field_is_invalid() {
        for args in [
            json!(null),
            json!("3333333333333333"),
            json!({}),
            json!({"agent": null}),
            json!({"agent": 5}),
            json!({"agent": "canary"}),
            json!({"agent": "3333333333333333", "canary": true}),
        ] {
            let error = check(&args).expect_err("refused");
            assert_eq!(error.code, ErrorCode::Invalid, "{args}");
            assert!(!format!("{error:?}").contains("canary"), "{error:?}");
        }
    }
}
