//! The plugins' and skills' ops on the wire: `plugins.list`, `plugins.info`, `skills.list`,
//! `skills.info` and `item.set`, and in `edit` those of a skill's text. It checks each op's
//! arguments and maps the op to the use case that answers it.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{CommandName, PluginName, PluginState, ProjectKey, SkillName, SkillState};
use nika_kernel::ops::OpName;
use serde::Deserialize;
use serde_json::{Value, json, to_value, to_vec};

use crate::features::extensions::app::ExtensionsService;
use crate::features::projects::ItemChange;
use crate::shared::fields::is_reserved;
use crate::shared::fitting::fitting;
use crate::shared::op_args::{args, parsed};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{invalid_field, refusal};

mod edit;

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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillArgs {
    name: Value,
    plugin: Option<Value>,
    project: Option<ProjectKey>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemArgs {
    scope: Value,
    kind: Value,
    name: Value,
    state: Value,
}

/// The `scope` of `item.set` that means every project.
const SETTINGS: &str = "settings";

/// The skill a request names.
struct SkillAsked {
    name: String,
    plugin: Option<PluginName>,
    project: Option<ProjectKey>,
}

/// Adds the ops of plugins and skills to `table`.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 15 of E3.2 wires the plugins' ops")
)]
pub(crate) fn register(table: OpTable, extensions: &Arc<ExtensionsService>) -> OpTable {
    let table = register_skills(register_plugins(table, extensions), extensions);
    register_items(edit::register(table, extensions), extensions)
}

fn register_items(table: OpTable, extensions: &Arc<ExtensionsService>) -> OpTable {
    let for_set = Arc::clone(extensions);
    table.with(
        OpName::ItemSet,
        |args| item_args(args).map(drop),
        Box::new(move |ctx| {
            let (key, change) = item_args(args(ctx)?)?;
            let states = for_set.set_item(key.as_ref(), &change)?;
            to_value(states).map_err(|_| refusal(ErrorCode::Internal))
        }),
    )
}

/// `{"scope": "settings" | key, "kind": "plugin" | "skill", "name": text, "state": word | null}`,
/// judged in the order `kind`, `name`, `state`, `scope`. No key is the settings.
fn item_args(args: &Value) -> Result<(Option<ProjectKey>, ItemChange), ErrorBody> {
    let ItemArgs {
        scope,
        kind,
        name,
        state,
    } = parsed(args)?;
    let change = item_change(&kind, &name, &state)?;
    let key = match scope.as_str() {
        Some(SETTINGS) => None,
        text => Some(
            text.and_then(|key| ProjectKey::parse(key).ok())
                .ok_or_else(|| invalid_field("scope", "must be settings or a project key"))?,
        ),
    };
    Ok((key, change))
}

fn item_change(kind: &Value, name: &Value, state: &Value) -> Result<ItemChange, ErrorBody> {
    match kind.as_str() {
        Some("plugin") => {
            let id = plugin_id(name, "name")?;
            let state = item_state(state, PluginState::parse, "must be on, off or null")?;
            Ok(ItemChange::Plugin(id, state))
        }
        Some("skill") => {
            let name = name
                .as_str()
                .filter(|name| !is_reserved(name))
                .and_then(|name| SkillName::parse(name).ok())
                .ok_or_else(|| invalid_field("name", "must be a skill name"))?;
            let why = "must be on, name-only, user-invocable-only, off or null";
            let state = item_state(state, SkillState::parse, why)?;
            Ok(ItemChange::Skill(name, state))
        }
        _ => Err(invalid_field("kind", "must be plugin or skill")),
    }
}

/// `null` as `None`, else the word as `read` reads it.
fn item_state<S, E>(
    value: &Value,
    read: impl FnOnce(&str) -> Result<S, E>,
    why: &'static str,
) -> Result<Option<S>, ErrorBody> {
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_str()
        .and_then(|word| read(word).ok())
        .map(Some)
        .ok_or_else(|| invalid_field("state", why))
}

fn register_plugins(table: OpTable, extensions: &Arc<ExtensionsService>) -> OpTable {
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

fn register_skills(table: OpTable, extensions: &Arc<ExtensionsService>) -> OpTable {
    let for_list = Arc::clone(extensions);
    let for_info = Arc::clone(extensions);
    table
        .with(
            OpName::SkillsList,
            |args| parsed::<ListArgs>(args).map(drop),
            Box::new(move |ctx| {
                let ListArgs { project } = parsed(args(ctx)?)?;
                let (rows, states) = for_list.skills(project.as_ref())?;
                let empty = json!({"skills": [], "states": states});
                let used = to_vec(&empty).map_err(|_| refusal(ErrorCode::Internal))?;
                let skills = fitting(rows, used.len())?;
                Ok(json!({"skills": skills, "states": states}))
            }),
        )
        .with(
            OpName::SkillsInfo,
            |args| skill_args(args).map(drop),
            Box::new(move |ctx| {
                let SkillAsked {
                    name,
                    plugin,
                    project,
                } = skill_args(args(ctx)?)?;
                let info = for_info.skill(&name, plugin.as_ref(), project.as_ref())?;
                to_value(info).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
}

/// `{"name": "<plugin>@<marketplace>", "project"?: key}`.
fn info_args(args: &Value) -> Result<(PluginName, Option<ProjectKey>), ErrorBody> {
    let InfoArgs { name, project } = parsed(args)?;
    Ok((plugin_id(&name, "name")?, project))
}

/// `{"name": text, "plugin"?: "<plugin>@<marketplace>", "project"?: key}`: the folder of a user
/// or project skill, or the name a plugin's skill is listed with.
fn skill_args(args: &Value) -> Result<SkillAsked, ErrorBody> {
    let SkillArgs {
        name,
        plugin,
        project,
    } = parsed(args)?;
    let plugin = plugin.map(|id| plugin_id(&id, "plugin")).transpose()?;
    let holds = |name: &&str| match plugin {
        None => SkillName::parse(name).is_ok(),
        Some(_) => CommandName::parse(name).is_ok(),
    };
    let name = name
        .as_str()
        .filter(holds)
        .ok_or_else(|| invalid_field("name", "must be a skill name"))?
        .to_owned();
    Ok(SkillAsked {
        name,
        plugin,
        project,
    })
}

fn plugin_id(value: &Value, field: &str) -> Result<PluginName, ErrorBody> {
    value
        .as_str()
        .and_then(|name| PluginName::parse(name).ok())
        .ok_or_else(|| invalid_field(field, "must be <plugin>@<marketplace>"))
}
