//! The settings' ops on the wire: the settings themselves and the lists their page picks from.
//! It checks each op's arguments and maps the op to the use case that answers it.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::ProjectKey;
use nika_kernel::ops::OpName;
use nika_kernel::view::{CommandRow, PAGE_MAX};
use serde::Deserialize;
use serde_json::{Map, Value, json, to_value, to_vec};

use crate::features::settings::app::{CommandsService, Lists, SettingsService, modes_answer};
use crate::features::settings::domain::catalog::MODEL_CATALOG;
use crate::shared::op_args::{NoArgs, args, parsed};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::refusal;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetArgs {
    patch: Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveKindsArgs {
    kinds: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandsArgs {
    project: Option<ProjectKey>,
}

/// Adds `commands.list` to `table`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 15 of E3.2 wires `commands.list`")
)]
pub(crate) fn register_commands(table: OpTable, commands: &Arc<CommandsService>) -> OpTable {
    let commands = Arc::clone(commands);
    table.with(
        OpName::CommandsList,
        |args| parsed::<CommandsArgs>(args).map(drop),
        Box::new(move |ctx| {
            let CommandsArgs { project } = parsed(args(ctx)?)?;
            let rows = fitting(commands.list(project.as_ref())?)?;
            Ok(json!({"commands": rows}))
        }),
    )
}

/// The first rows of `rows`, in the order they are shown, whose answer is at most [`PAGE_MAX`]
/// bytes, so that it fits one frame.
fn fitting(mut rows: Vec<CommandRow>) -> Result<Vec<CommandRow>, ErrorBody> {
    let mut bytes = r#"{"commands":[]}"#.len();
    let mut kept = 0;
    for row in &rows {
        let row = to_vec(row).map_err(|_| refusal(ErrorCode::Internal))?;
        // A comma before every row but the first.
        bytes += row.len() + usize::from(kept > 0);
        if bytes > PAGE_MAX {
            break;
        }
        kept += 1;
    }
    rows.truncate(kept);
    Ok(rows)
}

/// Adds `kinds.list` and `kinds.save` to `table`.
fn register_kinds(table: OpTable, lists: &Arc<Lists>) -> OpTable {
    let for_list = Arc::clone(lists);
    let for_save = Arc::clone(lists);
    table
        .with(
            OpName::KindsList,
            |args| parsed::<NoArgs>(args).map(drop),
            Box::new(move |_| to_value(for_list.kinds()).map_err(|_| refusal(ErrorCode::Internal))),
        )
        .with(
            OpName::KindsSave,
            // The entries are judged by the use case, which names the bad one.
            |args| parsed::<SaveKindsArgs>(args).map(drop),
            Box::new(move |ctx| {
                let SaveKindsArgs { kinds } = parsed(args(ctx)?)?;
                let view = for_save.save_kinds(&json!({"kinds": kinds}))?;
                to_value(view).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
}

/// Adds the ops of the lists to `table`: the models, the modes, the templates and the kinds.
pub(crate) fn register_lists(table: OpTable, lists: &Arc<Lists>) -> OpTable {
    let for_templates = Arc::clone(lists);
    register_kinds(table, lists)
        .with(
            OpName::ModelsList,
            |args| parsed::<NoArgs>(args).map(drop),
            Box::new(|_| Ok(json!({"models": MODEL_CATALOG}))),
        )
        .with(
            OpName::ModesList,
            |args| parsed::<NoArgs>(args).map(drop),
            Box::new(|_| Ok(modes_answer())),
        )
        .with(
            OpName::TemplatesList,
            |args| parsed::<NoArgs>(args).map(drop),
            Box::new(move |_| Ok(json!({"templates": for_templates.templates()}))),
        )
}

/// Adds the settings' ops to `table`.
pub(crate) fn register(table: OpTable, settings: &Arc<SettingsService>) -> OpTable {
    let for_get = Arc::clone(settings);
    let for_set = Arc::clone(settings);
    table
        .with(
            OpName::SettingsGet,
            |args| parsed::<NoArgs>(args).map(drop),
            Box::new(move |_| to_value(for_get.get()).map_err(|_| refusal(ErrorCode::Internal))),
        )
        .with(
            OpName::SettingsSet,
            // The values of the patch are judged under the store's lock, not here.
            |args| parsed::<SetArgs>(args).map(drop),
            Box::new(move |ctx| {
                let view = for_set.set(&parsed::<SetArgs>(args(ctx)?)?.patch)?;
                to_value(view).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
}
