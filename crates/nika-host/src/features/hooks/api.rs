//! The `hook.deliver` op on the wire: the second hook transport, `nika hook` over the local
//! channel.
//!
//! The call goes to the same router as an HTTP hook. Most calls are answered in the request's own
//! reply. A held permission request is not: its connection leaves its thread, and the parker
//! writes the reply when the router gives it.

use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::HookToken;
use nika_kernel::ops::OpName;
use serde::Deserialize;
use serde_json::{Map, Value, from_value, json};

use crate::features::hooks::domain::{HookRelay, HookReply, Relayed, ReplySink};
use crate::features::sessions::{Caller, Sessions};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{AnswerWriter, Deferred, RequestCtx, refusal};

/// Adds `hook.deliver` to `table`: the token of a call is compared in `sessions`, and the call
/// goes on through `relay`.
pub(crate) fn register(
    table: OpTable,
    sessions: &Arc<Sessions>,
    relay: impl HookRelay + 'static,
) -> OpTable {
    let sessions = Arc::clone(sessions);
    table.with(
        OpName::HookDeliver,
        check_deliver,
        Box::new(move |ctx| deliver(&sessions, &relay, ctx)),
    )
}

/// What `hook.deliver` takes: exactly these three.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliverArgs {
    token: HookToken,
    event: String,
    body: Map<String, Value>,
}

fn deliver_args(args: &Value) -> Result<DeliverArgs, ErrorBody> {
    from_value(args.clone()).map_err(|_| refusal(ErrorCode::Invalid))
}

fn check_deliver(args: &Value) -> Result<(), ErrorBody> {
    deliver_args(args).map(drop)
}

fn deliver(
    sessions: &Sessions,
    relay: &dyn HookRelay,
    ctx: &RequestCtx,
) -> Result<Value, ErrorBody> {
    let req = ctx
        .req
        .as_ref()
        .ok_or_else(|| refusal(ErrorCode::Internal))?;
    let Some(Caller::Hook { agent }) = &ctx.caller else {
        return Err(refusal(ErrorCode::Forbidden));
    };
    let args = deliver_args(&req.args)?;
    // The agent table compares the token in constant time; it must be the caller's own.
    if sessions.by_hook_token(args.token.as_str()).as_ref() != Some(agent) {
        return Err(refusal(ErrorCode::Forbidden));
    }
    let body = Value::Object(args.body);
    let event = relay
        .event(&args.event, &body)
        .ok_or_else(|| refusal(ErrorCode::Invalid))?;
    match relay.relay(agent.clone(), event, body) {
        Relayed::Answered(reply) => data_of(reply),
        Relayed::Held(park) => {
            ctx.deferred.set(Some(Deferred::new(move |write| {
                park(Box::new(DeferredSink(write)));
            })));
            // Not sent: the server writes the parked answer instead.
            Ok(json!({}))
        }
    }
}

/// The reply's `data`: `{}`, or for a second held request the conflict the caller is told
/// (Ruling P6).
fn data_of(reply: HookReply) -> Result<Value, ErrorBody> {
    match reply {
        HookReply::Empty => Ok(json!({})),
        HookReply::Refused(_) => Err(ErrorBody {
            code: ErrorCode::Conflict,
            reason: Some(ConflictReason::HookPending.as_str().to_owned()),
            detail: None,
        }),
    }
}

/// The answer of a parked call, written as its connection's reply.
struct DeferredSink(AnswerWriter);

impl ReplySink for DeferredSink {
    fn send(self: Box<Self>, reply: HookReply) {
        (self.0)(data_of(reply));
    }
}
