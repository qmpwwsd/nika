//! The plugins' ops on the wire: `plugins.list` and `plugins.info`. It checks each op's
//! arguments and maps the op to the use case that answers it.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{PluginName, ProjectKey};
use nika_kernel::ops::OpName;
use serde::Deserialize;
use serde_json::{Value, json, to_value};

use crate::features::extensions::app::ExtensionsService;
use crate::shared::op_args::{args, parsed};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{invalid_field, refusal};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    project: Option<ProjectKey>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InfoArgs {
    name: Value,
    project: Option<ProjectKey>,
}

/// Adds `plugins.list` and `plugins.info` to `table`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 15 of E3.2 wires the plugins' ops")
)]
pub(crate) fn register(table: OpTable, extensions: &Arc<ExtensionsService>) -> OpTable {
    let for_list = Arc::clone(extensions);
    let for_info = Arc::clone(extensions);
    table
        .with(
            OpName::PluginsList,
            |args| parsed::<ListArgs>(args).map(drop),
            Box::new(move |ctx| {
                let ListArgs { project } = parsed(args(ctx)?)?;
                let (plugins, states) = for_list.plugins(project.as_ref())?;
                Ok(json!({"plugins": plugins, "states": states}))
            }),
        )
        .with(
            OpName::PluginsInfo,
            |args| info_args(args).map(drop),
            Box::new(move |ctx| {
                let (id, project) = info_args(args(ctx)?)?;
                let info = for_info.plugin(&id, project.as_ref())?;
                to_value(info).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
}

/// `{"name": "<plugin>@<marketplace>", "project"?: key}`.
fn info_args(args: &Value) -> Result<(PluginName, Option<ProjectKey>), ErrorBody> {
    let InfoArgs { name, project } = parsed(args)?;
    let id = name
        .as_str()
        .and_then(|name| PluginName::parse(name).ok())
        .ok_or_else(|| invalid_field("name", "must be <plugin>@<marketplace>"))?;
    Ok((id, project))
}
