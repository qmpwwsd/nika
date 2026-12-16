//! Who a connection is and what it may ask: the `identity` and `caps` stages of the pipeline, and
//! the table of agents.
//!
//! `identity` is still provisional: it takes every local client for the user, until E1.3 replaces
//! it with the real rule. `caps` applies the role table of `domain::caps`.

use nika_kernel::error::ErrorCode;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{AgentRow, ClientKind, HelloArgs};
use serde_json::from_value;

use crate::features::sessions::domain::caps;
use crate::shared::caller::Caller;
use crate::shared::pipeline::{RequestCtx, Stage, StageResult, refusal};

/// The agents the host knows. The table is empty until E1.4 starts agents.
pub(crate) struct Sessions {
    table: Vec<AgentRow>,
}

impl Sessions {
    /// A host that knows no agent.
    pub(crate) const fn new() -> Self {
        Self { table: Vec::new() }
    }

    /// The agents `caller` may see. E1.4 narrows this by who is asking.
    pub(crate) fn rows(&self, _caller: &Caller) -> Vec<AgentRow> {
        self.table.clone()
    }

    /// How many agents the host runs.
    pub(crate) fn agent_count(&self) -> u32 {
        u32::try_from(self.table.len()).unwrap_or(u32::MAX)
    }
}

/// Decides who the connection is, from its `hello`.
///
/// Any op but `hello` before a `hello` is `forbidden`. A `hello` of a client that is not remote
/// makes the caller the user; a `remote` client is `unsupported`, and a second `hello` is
/// `invalid`. A refused `hello` makes no caller.
pub(crate) struct Identity;

impl Stage for Identity {
    fn name(&self) -> &'static str {
        "identity"
    }

    fn run(&self, ctx: &mut RequestCtx) -> StageResult {
        let (Some(op), Some(req)) = (ctx.op, ctx.req.as_ref()) else {
            return StageResult::Reject(refusal(ErrorCode::Internal));
        };
        if op != OpName::Hello {
            return if ctx.caller.is_some() {
                StageResult::Continue
            } else {
                StageResult::Reject(refusal(ErrorCode::Forbidden))
            };
        }
        if ctx.caller.is_some() {
            return StageResult::Reject(refusal(ErrorCode::Invalid));
        }
        let Ok(args) = from_value::<HelloArgs>(req.args.clone()) else {
            return StageResult::Reject(refusal(ErrorCode::Invalid));
        };
        if args.client == ClientKind::Remote {
            return StageResult::Reject(refusal(ErrorCode::Unsupported));
        }
        ctx.client = Some(args.client);
        ctx.caller = Some(Caller::User);
        StageResult::Continue
    }
}

/// Refuses the ops a caller may not ask, and any op of a connection with no caller. `shutdown` is
/// only the verified app's, which `identity` does not make yet, so no client may ask it.
pub(crate) struct Caps;

impl Stage for Caps {
    fn name(&self) -> &'static str {
        "caps"
    }

    fn run(&self, ctx: &mut RequestCtx) -> StageResult {
        let Some(op) = ctx.op else {
            return StageResult::Reject(refusal(ErrorCode::Internal));
        };
        match ctx.caller.as_ref() {
            Some(caller) if caps::allowed(caller, op) => StageResult::Continue,
            _ => StageResult::Reject(refusal(ErrorCode::Forbidden)),
        }
    }
}

#[cfg(test)]
mod tests {
    use nika_kernel::ids::AgentId;
    use serde_json::{Value, json};

    use super::*;
    use crate::shared::caller::AgentRole;
    use crate::shared::pipeline::ConnInfo;

    fn ctx(op: OpName, args: Value) -> RequestCtx {
        let mut ctx = RequestCtx::new(ConnInfo { peer_pid: 1 });
        ctx.begin(Vec::new());
        ctx.op = Some(op);
        ctx.req = Some(nika_kernel::proto::Request::new(1, op.as_str(), args));
        ctx
    }

    fn hello_as(client: &str) -> RequestCtx {
        let args = json!({"proto": [1, 0], "client": client, "version": "1"});
        ctx(OpName::Hello, args)
    }

    fn refused(code: ErrorCode) -> StageResult {
        StageResult::Reject(refusal(code))
    }

    #[test]
    fn pos_a_host_that_starts_no_agent_knows_none() {
        let sessions = Sessions::new();
        assert_eq!(sessions.rows(&Caller::User), Vec::new());
        assert_eq!(sessions.agent_count(), 0);
    }

    #[test]
    fn pos_hello_of_a_local_client_makes_the_user() {
        for (name, kind) in [
            ("cli", ClientKind::Cli),
            ("app", ClientKind::App),
            ("hook", ClientKind::Hook),
        ] {
            let mut ctx = hello_as(name);
            assert_eq!(Identity.run(&mut ctx), StageResult::Continue, "{name}");
            assert_eq!(ctx.caller, Some(Caller::User), "{name}");
            assert_eq!(ctx.client, Some(kind), "{name}");
        }
    }

    #[test]
    fn neg_hello_of_a_remote_client_is_unsupported_and_makes_no_caller() {
        let mut ctx = hello_as("remote");
        assert_eq!(Identity.run(&mut ctx), refused(ErrorCode::Unsupported));
        assert_eq!((ctx.caller, ctx.client), (None, None));
    }

    #[test]
    fn neg_hello_arguments_of_the_wrong_shape_are_invalid_and_make_no_caller() {
        for args in [
            json!({}),
            json!({"proto": [1, 0], "client": "cli"}),
            json!({"proto": [1, 0], "client": "browser", "version": "1"}),
            json!({"proto": [1, 0], "client": "cli", "version": "1", "extra": 1}),
            json!([1, 0]),
            Value::Null,
        ] {
            let mut ctx = ctx(OpName::Hello, args.clone());
            assert_eq!(
                Identity.run(&mut ctx),
                refused(ErrorCode::Invalid),
                "{args}"
            );
            assert_eq!(ctx.caller, None, "{args}");
        }
    }

    #[test]
    fn neg_a_second_hello_is_invalid_and_keeps_the_caller() {
        let mut ctx = hello_as("cli");
        assert_eq!(Identity.run(&mut ctx), StageResult::Continue);
        assert_eq!(Identity.run(&mut ctx), refused(ErrorCode::Invalid));
        assert_eq!(ctx.caller, Some(Caller::User));
    }

    #[test]
    fn neg_any_op_but_hello_before_hello_is_forbidden() {
        for op in [
            OpName::Ping,
            OpName::Status,
            OpName::Shutdown,
            OpName::AgentSpawn,
            OpName::HookDeliver,
        ] {
            let mut ctx = ctx(op, json!({}));
            assert_eq!(
                Identity.run(&mut ctx),
                refused(ErrorCode::Forbidden),
                "{op:?}"
            );
            assert_eq!(ctx.caller, None);
        }
    }

    #[test]
    fn pos_an_op_after_hello_goes_on() {
        let mut ctx = ctx(OpName::Ping, json!({}));
        ctx.caller = Some(Caller::User);
        assert_eq!(Identity.run(&mut ctx), StageResult::Continue);
    }

    #[test]
    fn neg_identity_without_a_decoded_request_is_an_internal_error() {
        let mut ctx = RequestCtx::new(ConnInfo { peer_pid: 1 });
        assert_eq!(Identity.run(&mut ctx), refused(ErrorCode::Internal));
    }

    #[test]
    fn pos_caps_allow_hello_ping_and_status_for_the_user() {
        for op in [OpName::Hello, OpName::Ping, OpName::Status] {
            let mut ctx = ctx(op, json!({}));
            ctx.caller = Some(Caller::User);
            assert_eq!(Caps.run(&mut ctx), StageResult::Continue, "{op:?}");
        }
    }

    #[test]
    fn pos_caps_let_the_verified_app_shut_down() {
        let mut ctx = ctx(OpName::Shutdown, json!({"end_agents": true}));
        ctx.caller = Some(Caller::VerifiedApp);
        assert_eq!(Caps.run(&mut ctx), StageResult::Continue);
    }

    #[test]
    fn neg_caps_refuse_shutdown_for_every_caller_but_the_app() {
        let callers = [
            Caller::User,
            Caller::Agent {
                id: AgentId::from_bytes([0x11; 8]),
                role: AgentRole::Orchestrator,
            },
            Caller::Hook {
                agent: AgentId::from_bytes([0x11; 8]),
            },
            Caller::OutsideAgent,
        ];
        for caller in callers {
            let mut ctx = ctx(OpName::Shutdown, json!({"end_agents": true}));
            ctx.caller = Some(caller.clone());
            assert_eq!(
                Caps.run(&mut ctx),
                refused(ErrorCode::Forbidden),
                "{caller:?}"
            );
        }
    }

    #[test]
    fn neg_caps_without_a_caller_or_an_op_fail_closed() {
        let mut no_caller = ctx(OpName::Ping, json!({}));
        assert_eq!(Caps.run(&mut no_caller), refused(ErrorCode::Forbidden));
        let mut no_op = RequestCtx::new(ConnInfo { peer_pid: 1 });
        no_op.caller = Some(Caller::User);
        assert_eq!(Caps.run(&mut no_op), refused(ErrorCode::Internal));
    }
}
