//! `session.view`, `session.resize` and `session.attach` on the wire: checks their arguments and
//! maps them to the [`ControlService`]. `session.keys` and `session.input` are in `keys`,
//! `session.stop` and `session.end` are in `stop`.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use serde_json::Value;

use crate::features::control::app::ControlService;
use crate::features::sessions::TermSize;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{RequestCtx, invalid_field, refusal};

mod keys;
mod stop;

/// The smallest size there is, to check one side of a size on its own.
const LEAST: (u16, u16) = (40, 10);

/// Adds the ops of the `control` feature to `table`.
pub(crate) fn register(table: OpTable, service: &Arc<ControlService>) -> OpTable {
    let for_view = Arc::clone(service);
    let for_resize = Arc::clone(service);
    let for_attach = Arc::clone(service);
    stop::register(keys::register(table, service), service)
        .with(
            OpName::SessionView,
            check_view,
            Box::new(move |ctx| {
                let (id, size) = view_args(args(ctx)?)?;
                for_view.view(ctx, &id, size)
            }),
        )
        .with(
            OpName::SessionResize,
            check_view,
            Box::new(move |ctx| {
                let (id, size) = view_args(args(ctx)?)?;
                for_resize.resize(&id, size)
            }),
        )
        .with_recheck(
            OpName::SessionAttach,
            check_view,
            Box::new(move |ctx| {
                let (id, size) = view_args(args(ctx)?)?;
                for_attach.attach(ctx, &id, size)
            }),
        )
}

/// All three ops take the arguments of a [`ViewArgs`](nika_kernel::stream::ViewArgs).
fn check_view(args: &Value) -> Result<(), ErrorBody> {
    view_args(args).map(drop)
}

/// The agent and the size in `args`; the error names the field and quotes nothing of the request.
fn view_args(args: &Value) -> Result<(AgentId, TermSize), ErrorBody> {
    let fields = ["agent", "cols", "rows"];
    let object = args
        .as_object()
        .filter(|o| o.keys().all(|key| fields.contains(&key.as_str())))
        .ok_or_else(|| invalid_field("args", "must be an object of agent, cols and rows"))?;
    let id = object
        .get("agent")
        .and_then(Value::as_str)
        .and_then(|text| AgentId::parse(text).ok())
        .ok_or_else(|| invalid_field("agent", "must be an agent id"))?;
    let number = |name: &str| {
        object
            .get(name)
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok())
    };
    let cols = number("cols")
        .filter(|&cols| TermSize::new(cols, LEAST.1).is_some())
        .ok_or_else(|| invalid_field("cols", "must be an integer from 40 to 400"))?;
    let size = number("rows")
        .and_then(|rows| TermSize::new(cols, rows))
        .ok_or_else(|| invalid_field("rows", "must be an integer from 10 to 200"))?;
    Ok((id, size))
}

/// The arguments of the request.
fn args(ctx: &RequestCtx) -> Result<&Value, ErrorBody> {
    let req = ctx.req.as_ref();
    req.map(|req| &req.args)
        .ok_or_else(|| refusal(ErrorCode::Internal))
}
