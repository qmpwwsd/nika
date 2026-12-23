//! How an op reads the arguments of its request.

use nika_kernel::error::{ErrorBody, ErrorCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, from_value};

use crate::shared::pipeline::{RequestCtx, refusal};

/// The arguments of an op that takes none.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoArgs {}

/// The arguments of the request; the pipeline always has one before a handler runs.
pub(crate) fn args(ctx: &RequestCtx) -> Result<&Value, ErrorBody> {
    let req = ctx.req.as_ref();
    req.map(|req| &req.args)
        .ok_or_else(|| refusal(ErrorCode::Internal))
}

/// `args` as `T`, an object with exactly its fields.
///
/// # Errors
///
/// `invalid`, with no detail.
pub(crate) fn parsed<T: DeserializeOwned>(args: &Value) -> Result<T, ErrorBody> {
    // serde reads a struct from a list too, which no op takes.
    if !args.is_object() {
        return Err(refusal(ErrorCode::Invalid));
    }
    from_value(args.clone()).map_err(|_| refusal(ErrorCode::Invalid))
}
