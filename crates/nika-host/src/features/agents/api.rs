//! The `agent.spawn` op on the wire. It checks the arguments and maps the spawner's refusals to
//! error kinds that hold no text of the OS and no path.

use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::{AgentName, Brief, ModelId, ProjectKey};
use nika_kernel::ops::OpName;
use serde::Deserialize;
use serde_json::{Value, from_value, json};

use crate::features::agents::app::AgentSpawner;
use crate::features::agents::domain::{SpawnRefused, SpawnRequest};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{RequestCtx, refusal};

/// Adds `agent.spawn` to `table`.
pub(crate) fn register(table: OpTable, spawner: &Arc<AgentSpawner>) -> OpTable {
    let spawner = Arc::clone(spawner);
    table.with(
        OpName::AgentSpawn,
        check_spawn,
        Box::new(move |ctx| spawn(&spawner, ctx)),
    )
}

/// What `agent.spawn` takes: exactly these four, each of the shape its id has. A key the host does
/// not know is `not_found`, later; an unknown field, such as a flag or a folder, is `invalid`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnArgs {
    project: ProjectKey,
    name: AgentName,
    model: ModelId,
    brief: Brief,
}

fn spawn_args(args: &Value) -> Result<SpawnArgs, ErrorBody> {
    from_value(args.clone()).map_err(|_| refusal(ErrorCode::Invalid))
}

fn check_spawn(args: &Value) -> Result<(), ErrorBody> {
    spawn_args(args).map(drop)
}

fn spawn(spawner: &AgentSpawner, ctx: &RequestCtx) -> Result<Value, ErrorBody> {
    let req = ctx
        .req
        .as_ref()
        .ok_or_else(|| refusal(ErrorCode::Internal))?;
    let args = spawn_args(&req.args)?;
    let name = args.name.clone();
    let started = spawner
        .spawn(SpawnRequest {
            project: args.project,
            name: args.name,
            model: args.model,
            brief: args.brief,
        })
        .map_err(refused)?;
    Ok(json!({
        "id": started.id.as_str(),
        "name": name.as_str(),
        "session": started.session.as_str(),
    }))
}

/// The error body of a refusal.
fn refused(why: SpawnRefused) -> ErrorBody {
    match why {
        SpawnRefused::UnknownProject => refusal(ErrorCode::NotFound),
        SpawnRefused::NameTaken => ErrorBody {
            code: ErrorCode::Conflict,
            reason: Some(ConflictReason::NameTaken.as_str().to_owned()),
            detail: None,
        },
        SpawnRefused::Unavailable => refusal(ErrorCode::Unavailable),
    }
}

#[cfg(test)]
pub(crate) mod fake;

#[cfg(test)]
mod tests;
