//! `session.stop` and `session.end` on the wire: checks their arguments and maps them to the
//! [`ControlService`](crate::features::control::app::ControlService).

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use serde_json::Value;

use super::args;
use super::keys::{agent, only};
use crate::features::control::app::{ControlService, EndBy};
use crate::shared::caller::Caller;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{invalid_field, refusal};

/// Adds `session.stop` and `session.end` to `table`. The command line may ask them, so the peer
/// is looked at again.
pub(super) fn register(table: OpTable, service: &Arc<ControlService>) -> OpTable {
    let (stops, ends) = (Arc::clone(service), Arc::clone(service));
    table
        .with_recheck(
            OpName::SessionStop,
            check,
            Box::new(move |ctx| stops.stop(&stop_args(args(ctx)?)?)),
        )
        .with_recheck(
            OpName::SessionEnd,
            check_end,
            Box::new(move |ctx| {
                let (id, force) = end_args(args(ctx)?)?;
                let by = end_by(ctx.caller.as_ref())?;
                if force {
                    ends.force_end(&id, by)
                } else {
                    ends.end(&id, by)
                }
            }),
        )
}

fn check_end(args: &Value) -> Result<(), ErrorBody> {
    end_args(args).map(drop)
}

/// The agent and whether to force the end, from `args`.
fn end_args(args: &Value) -> Result<(AgentId, bool), ErrorBody> {
    let fields = only(
        args,
        &["agent", "force"],
        "must be an object of agent and force",
    )?;
    let force = match fields.get("force") {
        None => false,
        Some(Value::Bool(force)) => *force,
        Some(_) => return Err(invalid_field("force", "must be true or false")),
    };
    Ok((agent(fields)?, force))
}

/// How `caller` ends a session: the app's user has confirmed, the command line's has not.
fn end_by(caller: Option<&Caller>) -> Result<EndBy, ErrorBody> {
    match caller {
        Some(Caller::VerifiedApp) => Ok(EndBy::App),
        Some(Caller::User) => Ok(EndBy::Command),
        _ => Err(refusal(ErrorCode::Forbidden)),
    }
}

fn check(args: &Value) -> Result<(), ErrorBody> {
    stop_args(args).map(drop)
}

/// The agent, from `args`; no error quotes anything of the request.
fn stop_args(args: &Value) -> Result<AgentId, ErrorBody> {
    agent(only(args, &["agent"], "must be an object of agent")?)
}

// Two attributes: clippy knows test code by `cfg(test)` alone.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod force_tests;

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
    fn pos_end_takes_an_agent_and_a_force_that_is_true_or_false() {
        for (args, force) in [
            (json!({"agent": "3333333333333333"}), false),
            (json!({"agent": "3333333333333333", "force": false}), false),
            (json!({"agent": "3333333333333333", "force": true}), true),
        ] {
            assert_eq!(
                end_args(&args),
                Ok((AgentId::from_bytes([0x33; 8]), force)),
                "{args}"
            );
        }
    }

    #[test]
    fn neg_end_takes_no_force_that_is_no_bool_and_no_other_field() {
        for args in [
            json!({}),
            json!({"agent": "3333333333333333", "force": 1}),
            json!({"agent": "3333333333333333", "force": "canary"}),
            json!({"agent": "3333333333333333", "force": null}),
            json!({"agent": "3333333333333333", "canary": true}),
            json!({"agent": "canary", "force": false}),
        ] {
            let error = check_end(&args).expect_err("refused");
            assert_eq!(error.code, ErrorCode::Invalid, "{args}");
            assert!(!format!("{error:?}").contains("canary"), "{error:?}");
        }
    }

    #[test]
    fn pos_the_app_ends_as_the_app_and_the_user_as_the_command_line() {
        assert_eq!(end_by(Some(&Caller::VerifiedApp)), Ok(EndBy::App));
        assert_eq!(end_by(Some(&Caller::User)), Ok(EndBy::Command));
    }

    #[test]
    fn neg_nobody_else_ends_a_session() {
        let error = end_by(None).expect_err("refused");
        assert_eq!(error.code, ErrorCode::Forbidden);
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
