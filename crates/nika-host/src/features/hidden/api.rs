//! The removed list's ops on the wire. An id or a key that is none names nothing; a request never
//! names a path.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{ProjectKey, SessionId};
use nika_kernel::ops::OpName;
use serde::Deserialize;
use serde_json::{Value, json, to_value};

use crate::features::hidden::app::HiddenService;
use crate::features::hidden::domain::store::Target;
use crate::shared::op_args::{NoArgs, args, parsed};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::refusal;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionArgs {
    session: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupArgs {
    group: Value,
}

/// `value` as an id; anything else names nothing.
fn id<T, E>(value: &Value, parse: impl Fn(&str) -> Result<T, E>) -> Result<T, ErrorBody> {
    let id = value.as_str().and_then(|text| parse(text).ok());
    id.ok_or_else(|| refusal(ErrorCode::NotFound))
}

fn session_args(args: &Value) -> Result<SessionId, ErrorBody> {
    id(&parsed::<SessionArgs>(args)?.session, SessionId::parse)
}

/// `general` is no project key, so it names no folder.
fn group_args(args: &Value) -> Result<ProjectKey, ErrorBody> {
    id(&parsed::<GroupArgs>(args)?.group, ProjectKey::parse)
}

/// Adds `hidden.list`, `session.remove`, `session.unhide`, `group.remove` and `group.unhide` to
/// `table`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 15 of E3.2 builds the host's table with it")
)]
pub(crate) fn register(table: OpTable, service: &Arc<HiddenService>) -> OpTable {
    let for_list = Arc::clone(service);
    let table = table.with(
        OpName::HiddenList,
        |args| parsed::<NoArgs>(args).map(drop),
        Box::new(move |_| to_value(for_list.list()).map_err(|_| refusal(ErrorCode::Internal))),
    );
    register_groups(register_sessions(table, service), service)
}

fn register_sessions(table: OpTable, service: &Arc<HiddenService>) -> OpTable {
    let for_remove = Arc::clone(service);
    let for_unhide = Arc::clone(service);
    table
        .with(
            OpName::SessionRemove,
            |args| session_args(args).map(drop),
            Box::new(move |ctx| {
                let dropped = for_remove.remove_session(session_args(args(ctx)?)?)?;
                Ok(json!({"hidden": true, "dropped": dropped}))
            }),
        )
        .with(
            OpName::SessionUnhide,
            |args| session_args(args).map(drop),
            Box::new(move |ctx| {
                for_unhide.show(&Target::Session(session_args(args(ctx)?)?))?;
                Ok(json!({"hidden": false}))
            }),
        )
}

fn register_groups(table: OpTable, service: &Arc<HiddenService>) -> OpTable {
    let for_remove = Arc::clone(service);
    let for_unhide = Arc::clone(service);
    table
        .with(
            OpName::GroupRemove,
            |args| group_args(args).map(drop),
            Box::new(move |ctx| {
                let removed = for_remove.remove_group(group_args(args(ctx)?)?)?;
                Ok(json!({
                    "hidden": true,
                    "sessions": removed.sessions,
                    "dropped": removed.dropped,
                }))
            }),
        )
        .with(
            OpName::GroupUnhide,
            |args| group_args(args).map(drop),
            Box::new(move |ctx| {
                for_unhide.show(&Target::Group(group_args(args(ctx)?)?))?;
                Ok(json!({"hidden": false}))
            }),
        )
}
