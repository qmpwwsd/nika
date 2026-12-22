//! The project list and each project's own config: their shapes and their checks. A bad list
//! entry is left out, a bad value of a project's config takes only its own field with it, each
//! with one warning.

use std::collections::BTreeMap;
use std::path::Path;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{
    ModelId, ModelRole, PermissionMode, PluginName, PluginState, ProjectKey, RunId, SessionId,
    SkillName, SkillState,
};
use nika_kernel::text::clean;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::shared::fields;
use crate::shared::pipeline::{invalid_field, refusal};

/// The most projects the list may have.
pub(crate) const PROJECTS_MAX: usize = 100;

/// The most characters of a project's name.
pub(crate) const NAME_MAX: usize = 255;

/// The most characters of the time a project was added.
const ADDED_AT_MAX: usize = 40;

/// The keys of one project's config.
const CONFIG_KEYS: [&str; 7] = [
    "plugins",
    "skills",
    "orchestratorSessionId",
    "orchestratorRun",
    "models",
    "permissionMode",
    "maxAgents",
];

/// A 0.x key of a project's config that no longer exists.
const PANE_PLACEMENT: &str = "panePlacement";

/// A project of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Project {
    pub(crate) key: ProjectKey,
    /// The real path of the folder.
    pub(crate) dir: String,
    pub(crate) name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) added_at: Option<String>,
}

/// What one project sets for itself; all else comes from the global settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectConfig {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) plugins: BTreeMap<PluginName, PluginState>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) skills: BTreeMap<SkillName, SkillState>,
    /// The session the user picked as the project's orchestrator.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) orchestrator_session_id: Option<SessionId>,
    /// The run of that orchestrator's conversation; only beside the session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) orchestrator_run: Option<RunId>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) models: BTreeMap<ModelRole, ModelId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) permission_mode: Option<PermissionMode>,
    /// 1 to 8.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) max_agents: Option<u8>,
}

/// The project list and the config of each project that sets something.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectsDoc {
    pub(crate) projects: Vec<Project>,
    pub(crate) per_project: BTreeMap<ProjectKey, ProjectConfig>,
}

/// The entry of the list that `value` is, if every part of it holds.
fn project(value: &Value, key_of: &dyn Fn(&str) -> Option<ProjectKey>) -> Option<Project> {
    let entry = value.as_object()?;
    let text = |field: &str| entry.get(field).and_then(Value::as_str);
    let dir = text("dir").filter(|dir| Path::new(dir).is_absolute())?;
    let key = key_of(dir).filter(|key| text("key") == Some(key.as_str()))?;
    let name = text("name").filter(|name| clean(name, NAME_MAX).as_deref() == Some(*name))?;
    let added_at = match entry.get("addedAt") {
        None => None,
        Some(value) => {
            let at = value.as_str()?;
            if at.chars().count() > ADDED_AT_MAX {
                return None;
            }
            Some(at.to_owned()).filter(|at| !at.is_empty())
        }
    };
    Some(Project {
        key,
        dir: dir.to_owned(),
        name: name.to_owned(),
        added_at,
    })
}

fn project_list(
    doc: &Map<String, Value>,
    key_of: &dyn Fn(&str) -> Option<ProjectKey>,
    warnings: &mut Vec<String>,
) -> Vec<Project> {
    let Some(value) = doc.get("projects") else {
        return Vec::new();
    };
    let Some(entries) = value.as_array() else {
        warnings.push("projects: must be a list; dropped".to_owned());
        return Vec::new();
    };
    if entries.len() > PROJECTS_MAX {
        warnings.push("projects: more than 100 entries; dropped".to_owned());
        return Vec::new();
    }
    let mut projects: Vec<Project> = Vec::new();
    for entry in entries {
        // The first entry of a key stays; a second one comes only from a hand edit.
        let fresh = project(entry, key_of)
            .filter(|project| !projects.iter().any(|listed| listed.key == project.key));
        match fresh {
            Some(project) => projects.push(project),
            None => warnings.push("projects entry dropped".to_owned()),
        }
    }
    projects
}

/// One project's entry, read field by field.
struct Entry<'a> {
    /// `perProject.<key>`.
    at: String,
    object: &'a Map<String, Value>,
    warnings: &'a mut Vec<String>,
}

impl<'a> Entry<'a> {
    fn get(&self, field: &str) -> Option<&'a Value> {
        self.object.get(field)
    }

    fn drop_field(&mut self, field: &str, why: &str) {
        let at = &self.at;
        self.warnings.push(format!("{at}.{field}: {why}; dropped"));
    }

    /// The value of `field` as `check` reads it, if it is there and holds.
    fn field<T>(
        &mut self,
        field: &str,
        check: impl FnOnce(&Value) -> Result<T, &'static str>,
    ) -> Option<T> {
        check(self.get(field)?)
            .map_err(|why| self.drop_field(field, why))
            .ok()
    }

    /// The map of names to states at `field`, empty when it cannot be used.
    fn items<N: Ord, S>(
        &mut self,
        field: &str,
        name: impl Fn(&str) -> Option<N>,
        state: impl Fn(&str) -> Option<S>,
    ) -> BTreeMap<N, S> {
        let Some(value) = self.get(field) else {
            return BTreeMap::new();
        };
        let at = format!("{}.{field}", self.at);
        fields::item_map(value, name, state, &at, self.warnings).unwrap_or_else(|error| {
            self.drop_field(field, error.why());
            BTreeMap::new()
        })
    }

    /// The plugins: a map of states, or the list of names 0.3.4 wrote, each of them on.
    fn plugins(&mut self) -> BTreeMap<PluginName, PluginState> {
        let Some(list) = self.get("plugins").and_then(Value::as_array) else {
            return self.items(
                "plugins",
                |name| PluginName::parse(name).ok(),
                |state| PluginState::parse(state).ok(),
            );
        };
        plugin_list(list).unwrap_or_else(|why| {
            self.drop_field("plugins", why);
            BTreeMap::new()
        })
    }

    /// The roles in their order, then a warning for each key that is no role.
    fn models(&mut self) -> BTreeMap<ModelRole, ModelId> {
        let mut models = BTreeMap::new();
        let Some(value) = self.get("models") else {
            return models;
        };
        let Some(object) = value.as_object() else {
            self.drop_field("models", "must be an object");
            return models;
        };
        for role in ModelRole::ALL {
            let Some(value) = object.get(role.as_str()) else {
                continue;
            };
            match fields::model(value) {
                Ok(model) => {
                    models.insert(role, model);
                }
                Err(why) => self.drop_field(&format!("models.{}", role.as_str()), why),
            }
        }
        let roles = ModelRole::ALL.map(ModelRole::as_str);
        let at = format!("{}.models", self.at);
        fields::unknown_keys(object, &roles, &at, self.warnings);
        models
    }

    /// The orchestrator's run, kept only beside its session.
    fn run_beside(&mut self, session: Option<&SessionId>) -> Option<RunId> {
        if session.is_none() {
            if self.get("orchestratorRun").is_some() {
                self.drop_field("orchestratorRun", "has no orchestrator");
            }
            return None;
        }
        self.field("orchestratorRun", |value| {
            value
                .as_str()
                .and_then(|text| RunId::parse(text).ok())
                .ok_or("must be 16 lowercase hex digits")
        })
    }
}

fn session_id(value: &Value) -> Result<SessionId, &'static str> {
    value
        .as_str()
        .and_then(|text| SessionId::parse(text).ok())
        .ok_or("must be a lowercase UUID")
}

/// The plugins of a 0.3.4 list.
fn plugin_list(list: &[Value]) -> Result<BTreeMap<PluginName, PluginState>, &'static str> {
    if list.len() > fields::ITEMS_MAX {
        return Err(fields::ItemsError::TooMany.why());
    }
    list.iter()
        .map(|name| {
            let name = name.as_str().and_then(|text| PluginName::parse(text).ok());
            name.map(|name| (name, PluginState::On))
                .ok_or("must be a list of plugin names")
        })
        .collect()
}

/// One project's config; an unknown key is warned about, `panePlacement` only reported.
fn config(mut entry: Entry<'_>, dropped: &mut Vec<&'static str>) -> ProjectConfig {
    if entry.get(PANE_PLACEMENT).is_some() {
        dropped.push(PANE_PLACEMENT);
    }
    let known: Vec<&str> = CONFIG_KEYS.into_iter().chain([PANE_PLACEMENT]).collect();
    fields::unknown_keys(entry.object, &known, &entry.at, entry.warnings);
    let plugins = entry.plugins();
    let skills = entry.items(
        "skills",
        |name| SkillName::parse(name).ok(),
        |state| SkillState::parse(state).ok(),
    );
    // The order of the fields is the order of their warnings.
    let session = entry.field("orchestratorSessionId", session_id);
    let permission_mode = entry.field("permissionMode", fields::permission_mode);
    let max_agents = entry.field("maxAgents", fields::max_agents);
    let models = entry.models();
    let orchestrator_run = entry.run_beside(session.as_ref());
    ProjectConfig {
        plugins,
        skills,
        orchestrator_session_id: session,
        orchestrator_run,
        models,
        permission_mode,
        max_agents,
    }
}

/// The entries of `perProject`, or what 0.3.3 kept in `plugins.perProject` when there is none.
fn entries(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Map<String, Value> {
    if let Some(value) = doc.get("perProject") {
        return value.as_object().cloned().unwrap_or_else(|| {
            warnings.push("perProject: must be an object; dropped".to_owned());
            Map::new()
        });
    }
    let legacy = doc.get("plugins").and_then(|group| group.get("perProject"));
    let Some(legacy) = legacy.and_then(Value::as_object) else {
        return Map::new();
    };
    legacy
        .iter()
        .map(|(key, entry)| {
            let entry = if entry.is_array() {
                json!({"plugins": entry})
            } else {
                entry.clone()
            };
            (key.clone(), entry)
        })
        .collect()
}

fn per_project(
    doc: &Map<String, Value>,
    warnings: &mut Vec<String>,
    dropped: &mut Vec<&'static str>,
) -> BTreeMap<ProjectKey, ProjectConfig> {
    let mut configs = BTreeMap::new();
    for (key, value) in &entries(doc, warnings) {
        let (Ok(parsed), Some(object)) = (ProjectKey::parse(key), value.as_object()) else {
            warnings.push(format!("perProject.{}: dropped", fields::shown(key)));
            continue;
        };
        let at = format!("perProject.{}", parsed.as_str());
        let entry = Entry {
            at,
            object,
            warnings,
        };
        let config = config(entry, dropped);
        if config != ProjectConfig::default() {
            configs.insert(parsed, config);
        }
    }
    configs
}

/// The project list and the per-project config of `doc`. `key_of` gives the key of a folder: an
/// entry of the list is kept only when its key is the one of its own folder.
pub(crate) fn projects_from(
    doc: &Map<String, Value>,
    key_of: &dyn Fn(&str) -> Option<ProjectKey>,
    warnings: &mut Vec<String>,
    dropped: &mut Vec<&'static str>,
) -> ProjectsDoc {
    ProjectsDoc {
        projects: project_list(doc, key_of, warnings),
        per_project: per_project(doc, warnings, dropped),
    }
}

/// The two top-level keys of `config.json`.
pub(crate) fn projects_to(doc: &ProjectsDoc) -> Map<String, Value> {
    // A struct of strings, numbers and maps with string keys always is a JSON object.
    match serde_json::to_value(doc) {
        Ok(Value::Object(object)) => object,
        _ => Map::new(),
    }
}

impl ProjectsDoc {
    /// Whether `key` is the key of a listed project.
    pub(crate) fn lists(&self, key: &ProjectKey) -> bool {
        self.projects.iter().any(|project| project.key == *key)
    }
}

/// A project's own models, mode and agent limit, as they are read and changed; `None` is not set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OwnSettings {
    /// Every role.
    pub(crate) models: BTreeMap<ModelRole, Option<ModelId>>,
    pub(crate) permission_mode: Option<PermissionMode>,
    pub(crate) max_agents: Option<u8>,
}

impl OwnSettings {
    /// What `config` sets; a project with no config sets nothing.
    pub(crate) fn of(config: Option<&ProjectConfig>) -> Self {
        Self {
            models: ModelRole::ALL
                .into_iter()
                .map(|role| (role, config.and_then(|c| c.models.get(&role).cloned())))
                .collect(),
            permission_mode: config.and_then(|c| c.permission_mode),
            max_agents: config.and_then(|c| c.max_agents),
        }
    }
}

/// A change of one of the [`OwnSettings`]; `None` clears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OwnChange {
    Models(BTreeMap<ModelRole, Option<ModelId>>),
    PermissionMode(Option<PermissionMode>),
    MaxAgents(Option<u8>),
}

impl OwnChange {
    /// Makes the change in `config`.
    pub(crate) fn apply(&self, config: &mut ProjectConfig) {
        match self {
            Self::Models(models) => {
                config.models = models
                    .iter()
                    .filter_map(|(role, model)| Some((*role, model.clone()?)))
                    .collect();
            }
            Self::PermissionMode(mode) => config.permission_mode = *mode,
            Self::MaxAgents(max) => config.max_agents = *max,
        }
    }
}

/// The key of a project as a request names it.
///
/// # Errors
///
/// `invalid`, with no detail, for anything but a key.
pub(crate) fn project_key(value: &Value) -> Result<ProjectKey, ErrorBody> {
    value
        .as_str()
        .and_then(|text| ProjectKey::parse(text).ok())
        .ok_or_else(|| refusal(ErrorCode::Invalid))
}

fn not_one_field() -> ErrorBody {
    invalid_field("args", "exactly one of models, permissionMode, maxAgents")
}

/// `null` as `None`, anything else as `read` reads it.
fn nullable<T>(
    value: &Value,
    read: impl FnOnce(&Value) -> Result<T, &'static str>,
) -> Result<Option<T>, &'static str> {
    if value.is_null() {
        Ok(None)
    } else {
        read(value).map(Some)
    }
}

/// The four roles, each with a model or `null`, and nothing else.
fn four_models(value: &Value) -> Option<BTreeMap<ModelRole, Option<ModelId>>> {
    let object = value
        .as_object()
        .filter(|object| object.len() == ModelRole::ALL.len())?;
    ModelRole::ALL
        .into_iter()
        .map(|role| {
            let model = nullable(object.get(role.as_str())?, fields::model).ok()?;
            Some((role, model))
        })
        .collect()
}

fn change_of(field: &str, value: &Value) -> Result<OwnChange, ErrorBody> {
    match field {
        "models" => four_models(value).map(OwnChange::Models).ok_or_else(|| {
            let why =
                "must have orchestrator, reasoner, builder and scout, each a model id or null";
            invalid_field("models", why)
        }),
        "permissionMode" => nullable(value, fields::permission_mode)
            .map(OwnChange::PermissionMode)
            .map_err(|why| invalid_field("permissionMode", why)),
        "maxAgents" => nullable(value, fields::max_agents)
            .map(OwnChange::MaxAgents)
            .map_err(|why| invalid_field("maxAgents", why)),
        _ => Err(not_one_field()),
    }
}

/// The arguments of a change: `key` and exactly one of the fields of [`OwnSettings`].
///
/// # Errors
///
/// `invalid`: for another shape, for a key that is none, and for a bad value, which the detail
/// names.
pub(crate) fn own_change(args: &Value) -> Result<(ProjectKey, OwnChange), ErrorBody> {
    let object = args.as_object().ok_or_else(not_one_field)?;
    let mut given = object.iter().filter(|(name, _)| name.as_str() != "key");
    let (Some((field, value)), None) = (given.next(), given.next()) else {
        return Err(not_one_field());
    };
    let key = project_key(object.get("key").unwrap_or(&Value::Null))?;
    Ok((key, change_of(field, value)?))
}

#[cfg(test)]
mod tests;
