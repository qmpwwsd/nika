//! The projects' ops on the wire: `projects.list`, `projects.add`, `projects.remove` and
//! `projects.settings.get` and `.set`. It checks each op's arguments and maps the op to the use
//! case that answers it.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::ProjectKey;
use nika_kernel::ops::OpName;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, from_value, json, to_value};

use crate::features::projects::app::Projects;
use crate::features::projects::domain::schema::{own_change, project_key};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{RequestCtx, refusal};

/// The most bytes the path of `projects.add` may have.
const PATH_MAX_BYTES: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddArgs {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyArgs {
    key: Value,
}

/// Adds the project list's ops and the own-settings ops to `table`.
pub(crate) fn register(table: OpTable, projects: &Arc<Projects>) -> OpTable {
    register_settings(register_list(table, projects), projects)
}

fn register_list(table: OpTable, projects: &Arc<Projects>) -> OpTable {
    let for_list = Arc::clone(projects);
    let for_add = Arc::clone(projects);
    let for_remove = Arc::clone(projects);
    table
        .with(
            OpName::ProjectsList,
            |args| parsed::<NoArgs>(args).map(drop),
            Box::new(move |_| Ok(json!({"projects": for_list.list()}))),
        )
        .with(
            OpName::ProjectsAdd,
            |args| add_args(args).map(drop),
            Box::new(move |ctx| {
                let added = for_add.add(&add_args(args(ctx)?)?.path)?;
                to_value(added).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
        .with(
            OpName::ProjectsRemove,
            |args| key_args(args).map(drop),
            Box::new(move |ctx| {
                for_remove.remove(&key_args(args(ctx)?)?)?;
                Ok(json!({}))
            }),
        )
}

fn register_settings(table: OpTable, projects: &Arc<Projects>) -> OpTable {
    let for_get = Arc::clone(projects);
    let for_set = Arc::clone(projects);
    table
        .with(
            OpName::ProjectsSettingsGet,
            |args| key_args(args).map(drop),
            Box::new(move |ctx| {
                let own = for_get.settings(&key_args(args(ctx)?)?)?;
                to_value(own).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
        .with(
            OpName::ProjectsSettingsSet,
            |args| own_change(args).map(drop),
            Box::new(move |ctx| {
                let (key, change) = own_change(args(ctx)?)?;
                let own = for_set.set_settings(&key, change)?;
                to_value(own).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
}

/// The arguments of the request; the pipeline always has one before a handler runs.
fn args(ctx: &RequestCtx) -> Result<&Value, ErrorBody> {
    let req = ctx.req.as_ref();
    req.map(|req| &req.args)
        .ok_or_else(|| refusal(ErrorCode::Internal))
}

/// `args` as `T`, an object with exactly its fields.
fn parsed<T: DeserializeOwned>(args: &Value) -> Result<T, ErrorBody> {
    // serde reads a struct from a list too, which no op takes.
    if !args.is_object() {
        return Err(refusal(ErrorCode::Invalid));
    }
    from_value(args.clone()).map_err(|_| refusal(ErrorCode::Invalid))
}

/// `{"key": key}`.
fn key_args(args: &Value) -> Result<ProjectKey, ErrorBody> {
    project_key(&parsed::<KeyArgs>(args)?.key)
}

/// `{"path": string}`, of at most [`PATH_MAX_BYTES`] bytes.
fn add_args(args: &Value) -> Result<AddArgs, ErrorBody> {
    let add: AddArgs = parsed(args)?;
    if add.path.len() > PATH_MAX_BYTES {
        return Err(refusal(ErrorCode::Invalid));
    }
    Ok(add)
}
