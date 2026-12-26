//! The global settings of `config.json`: their shapes, their defaults and the check of each
//! value. A bad value gives way to its default with one warning; the rest is kept.

use std::collections::BTreeMap;

use nika_kernel::error::ErrorBody;
use nika_kernel::ids::{
    ModelId, ModelRole, PermissionMode, PluginName, PluginState, RcPrefix, SkillName, SkillState,
    TemplateName,
};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

use crate::features::settings::domain::choices::{
    AfterRestart, Density, Engine, Host, Notifications, PageWidth, SessionView, Sidebar,
    TerminalTheme, Theme,
};
use crate::shared::fields;
use crate::shared::pipeline::invalid_field;

/// The top-level keys of the settings, in the order they are written.
pub(crate) const SETTINGS_KEYS: [&str; 12] = [
    "models",
    "remoteControl",
    "permissionMode",
    "limits",
    "defaults",
    "rules",
    "ui",
    "compaction",
    "attachments",
    "terminal",
    "host",
    "notifications",
];

const NOT_A_BOOL: &str = "must be true or false";

/// The model of each role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Models {
    pub(crate) orchestrator: ModelId,
    pub(crate) reasoner: ModelId,
    pub(crate) builder: ModelId,
    pub(crate) scout: ModelId,
}

impl Default for Models {
    fn default() -> Self {
        Self {
            orchestrator: ModelId::default_for(ModelRole::Orchestrator),
            reasoner: ModelId::default_for(ModelRole::Reasoner),
            builder: ModelId::default_for(ModelRole::Builder),
            scout: ModelId::default_for(ModelRole::Scout),
        }
    }
}

/// Remote Control of the agents nika starts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct RemoteControl {
    pub(crate) enabled: bool,
    /// Written as `""` when there is none.
    #[serde(serialize_with = "prefix_or_empty")]
    pub(crate) prefix: Option<RcPrefix>,
}

#[expect(
    clippy::ref_option,
    reason = "serde's serialize_with passes the field by reference"
)]
fn prefix_or_empty<S: Serializer>(
    prefix: &Option<RcPrefix>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(prefix.as_ref().map_or("", RcPrefix::as_str))
}

/// The limits of spawning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Limits {
    /// 1 to 8.
    pub(crate) max_agents: u8,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_agents: 5 }
    }
}

/// The states of plugins and skills for every project; a name that is absent is not set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Defaults {
    pub(crate) plugins: BTreeMap<PluginName, PluginState>,
    pub(crate) skills: BTreeMap<SkillName, SkillState>,
}

/// The rules apply.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Rules {
    pub(crate) local_template: Option<TemplateName>,
}

/// The page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Ui {
    pub(crate) theme: Theme,
    pub(crate) single_key_shortcuts: bool,
    pub(crate) sidebar: Sidebar,
    pub(crate) page_width: PageWidth,
    pub(crate) density: Density,
    pub(crate) session_view: SessionView,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            single_key_shortcuts: true,
            sidebar: Sidebar::Full,
            page_width: PageWidth::Compact,
            density: Density::Comfortable,
            session_view: SessionView::Split,
        }
    }
}

/// The context window Claude compacts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompactWindow {
    /// 200000, 400000 or 1000000 tokens.
    Tokens(u32),
    /// The window of the session's model.
    Model,
}

impl CompactWindow {
    const SIZES: [u32; 3] = [200_000, 400_000, 1_000_000];

    fn read(value: &Value) -> Option<Self> {
        if value.as_str() == Some("model") {
            return Some(Self::Model);
        }
        let tokens = u32::try_from(value.as_u64()?).ok()?;
        Self::SIZES
            .contains(&tokens)
            .then_some(Self::Tokens(tokens))
    }
}

impl Serialize for CompactWindow {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Tokens(tokens) => serializer.serialize_u32(*tokens),
            Self::Model => serializer.serialize_str("model"),
        }
    }
}

/// Auto-compact of the sessions nika starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct Compaction {
    pub(crate) enabled: bool,
    /// 20 to 95.
    pub(crate) pct: u8,
    pub(crate) window: CompactWindow,
}

impl Default for Compaction {
    fn default() -> Self {
        Self {
            enabled: true,
            pct: 80,
            window: CompactWindow::Tokens(400_000),
        }
    }
}

/// The attachments of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Attachments {
    /// 1 to 30.
    pub(crate) keep_days: u8,
}

impl Default for Attachments {
    fn default() -> Self {
        Self { keep_days: 7 }
    }
}

/// The terminal of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct Terminal {
    pub(crate) engine: Engine,
    pub(crate) theme: TerminalTheme,
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            engine: Engine::Xterm,
            theme: TerminalTheme::Nika,
        }
    }
}

/// The global settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Settings {
    pub(crate) models: Models,
    pub(crate) remote_control: RemoteControl,
    pub(crate) permission_mode: PermissionMode,
    pub(crate) limits: Limits,
    pub(crate) defaults: Defaults,
    pub(crate) rules: Rules,
    pub(crate) ui: Ui,
    pub(crate) compaction: Compaction,
    pub(crate) attachments: Attachments,
    pub(crate) terminal: Terminal,
    pub(crate) host: Host,
    pub(crate) notifications: Notifications,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            models: Models::default(),
            remote_control: RemoteControl::default(),
            permission_mode: PermissionMode::Default,
            limits: Limits::default(),
            defaults: Defaults::default(),
            rules: Rules::default(),
            ui: Ui::default(),
            compaction: Compaction::default(),
            attachments: Attachments::default(),
            terminal: Terminal::default(),
            host: Host::default(),
            notifications: Notifications::default(),
        }
    }
}

/// Something of the document the reader could not use.
struct Problem {
    /// The group, or the one key outside a group.
    group: &'static str,
    /// The key in the group, when the problem is with one value of it.
    key: Option<&'static str>,
    why: &'static str,
    /// The line the lenient reading gives for it.
    warning: String,
}

impl Problem {
    /// Each of `lines` as a problem of the same place.
    fn lines(
        group: &'static str,
        key: Option<&'static str>,
        why: &'static str,
        lines: Vec<String>,
    ) -> impl Iterator<Item = Self> {
        lines.into_iter().map(move |warning| Self {
            group,
            key,
            why,
            warning,
        })
    }
}

/// One object of the document, read field by field.
struct Group<'a> {
    name: &'static str,
    object: Option<&'a Map<String, Value>>,
    problems: &'a mut Vec<Problem>,
}

impl<'a> Group<'a> {
    /// The group `name` of `doc`, whose keys are `keys`.
    fn open(
        doc: &'a Map<String, Value>,
        name: &'static str,
        keys: &[&str],
        problems: &'a mut Vec<Problem>,
    ) -> Self {
        let value = doc.get(name);
        let object = value.and_then(Value::as_object);
        match object {
            Some(object) => {
                let mut lines = Vec::new();
                fields::unknown_keys(object, keys, name, &mut lines);
                problems.extend(Problem::lines(name, None, "unknown key", lines));
            }
            None if value.is_some() => problems.push(Problem {
                group: name,
                key: None,
                why: "must be an object",
                warning: format!("{name}: must be an object; defaults used"),
            }),
            None => {}
        }
        Self {
            name,
            object,
            problems,
        }
    }

    /// The value of `key` as `check` reads it, or `default`.
    fn field<T>(
        &mut self,
        key: &'static str,
        default: T,
        check: impl FnOnce(&Value) -> Result<T, &'static str>,
    ) -> T {
        let Some(value) = self.object.and_then(|object| object.get(key)) else {
            return default;
        };
        check(value).unwrap_or_else(|why| {
            let name = self.name;
            self.problems.push(Problem {
                group: name,
                key: Some(key),
                why,
                warning: format!("{name}.{key}: {why}; default used"),
            });
            default
        })
    }

    /// The map of names to states at `key`, empty when it cannot be used.
    fn items<N: Ord, S>(
        &mut self,
        key: &'static str,
        name: impl Fn(&str) -> Option<N>,
        state: impl Fn(&str) -> Option<S>,
    ) -> BTreeMap<N, S> {
        let Some(value) = self.object.and_then(|object| object.get(key)) else {
            return BTreeMap::new();
        };
        let at = format!("{}.{key}", self.name);
        let mut lines = Vec::new();
        let read = fields::item_map(value, name, state, &at, &mut lines);
        let group = self.name;
        self.problems
            .extend(Problem::lines(group, Some(key), "entry dropped", lines));
        read.unwrap_or_else(|error| {
            let instead = match error {
                fields::ItemsError::NotObject => "default used",
                fields::ItemsError::TooMany => "dropped",
            };
            self.problems.push(Problem {
                group,
                key: Some(key),
                why: error.why(),
                warning: format!("{at}: {}; {instead}", error.why()),
            });
            BTreeMap::new()
        })
    }
}

fn bool_of(value: &Value) -> Result<bool, &'static str> {
    value.as_bool().ok_or(NOT_A_BOOL)
}

fn small(value: &Value, low: u64, high: u64, why: &'static str) -> Result<u8, &'static str> {
    fields::integer(value, low, high)
        .and_then(|n| u8::try_from(n).ok())
        .ok_or(why)
}

fn models(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Models {
    let keys = ModelRole::ALL.map(ModelRole::as_str);
    let mut group = Group::open(doc, "models", &keys, problems);
    let mut model =
        |role: ModelRole| group.field(role.as_str(), ModelId::default_for(role), fields::model);
    Models {
        orchestrator: model(ModelRole::Orchestrator),
        reasoner: model(ModelRole::Reasoner),
        builder: model(ModelRole::Builder),
        scout: model(ModelRole::Scout),
    }
}

fn prefix(value: &Value) -> Result<Option<RcPrefix>, &'static str> {
    let why = "must be empty or a prefix of a-z, 0-9 and -";
    match value.as_str() {
        Some("") => Ok(None),
        Some(text) => RcPrefix::parse(text).map(Some).map_err(|_| why),
        None => Err(why),
    }
}

fn remote_control(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> RemoteControl {
    let mut group = Group::open(doc, "remoteControl", &["enabled", "prefix"], problems);
    RemoteControl {
        enabled: group.field("enabled", false, bool_of),
        prefix: group.field("prefix", None, prefix),
    }
}

/// The one setting that is not in a group.
fn mode(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> PermissionMode {
    let Some(value) = doc.get("permissionMode") else {
        return PermissionMode::Default;
    };
    fields::permission_mode(value).unwrap_or_else(|why| {
        problems.push(Problem {
            group: "permissionMode",
            key: None,
            why,
            warning: format!("permissionMode: {why}; default used"),
        });
        PermissionMode::Default
    })
}

fn limits(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Limits {
    let mut group = Group::open(doc, "limits", &["maxAgents"], problems);
    Limits {
        max_agents: group.field(
            "maxAgents",
            Limits::default().max_agents,
            fields::max_agents,
        ),
    }
}

fn defaults(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Defaults {
    let mut group = Group::open(doc, "defaults", &["plugins", "skills"], problems);
    Defaults {
        plugins: group.items(
            "plugins",
            |name| PluginName::parse(name).ok(),
            |state| PluginState::parse(state).ok(),
        ),
        skills: group.items(
            "skills",
            |name| SkillName::parse(name).ok(),
            |state| SkillState::parse(state).ok(),
        ),
    }
}

fn template(value: &Value) -> Result<Option<TemplateName>, &'static str> {
    let why = "must be a template name or null";
    match value {
        Value::Null => Ok(None),
        Value::String(text) => TemplateName::parse(text).map(Some).map_err(|_| why),
        _ => Err(why),
    }
}

fn rules(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Rules {
    let mut group = Group::open(doc, "rules", &["localTemplate"], problems);
    Rules {
        local_template: group.field("localTemplate", None, template),
    }
}

fn ui(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Ui {
    let keys = [
        "theme",
        "singleKeyShortcuts",
        "sidebar",
        "pageWidth",
        "density",
        "sessionView",
    ];
    let mut group = Group::open(doc, "ui", &keys, problems);
    let d = Ui::default();
    Ui {
        theme: group.field("theme", d.theme, |v| {
            Theme::read(v).ok_or("must be system, light or dark")
        }),
        single_key_shortcuts: group.field("singleKeyShortcuts", d.single_key_shortcuts, bool_of),
        sidebar: group.field("sidebar", d.sidebar, |v| {
            Sidebar::read(v).ok_or("must be full or rail")
        }),
        page_width: group.field("pageWidth", d.page_width, |v| {
            PageWidth::read(v).ok_or("must be full or compact")
        }),
        density: group.field("density", d.density, |v| {
            Density::read(v).ok_or("must be comfortable or compact")
        }),
        session_view: group.field("sessionView", d.session_view, |v| {
            SessionView::read(v).ok_or("must be chat, split or terminal")
        }),
    }
}

fn host(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Host {
    let mut group = Group::open(doc, "host", &["afterRestart"], problems);
    let d = Host::default();
    Host {
        after_restart: group.field("afterRestart", d.after_restart, |v| {
            AfterRestart::read(v).ok_or("must be ask, resume or nothing")
        }),
    }
}

fn notifications(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Notifications {
    let keys = ["needsYou", "workflowFailed"];
    let mut group = Group::open(doc, "notifications", &keys, problems);
    let d = Notifications::default();
    Notifications {
        needs_you: group.field("needsYou", d.needs_you, bool_of),
        workflow_failed: group.field("workflowFailed", d.workflow_failed, bool_of),
    }
}

fn compaction(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Compaction {
    let mut group = Group::open(doc, "compaction", &["enabled", "pct", "window"], problems);
    let d = Compaction::default();
    Compaction {
        enabled: group.field("enabled", d.enabled, bool_of),
        pct: group.field("pct", d.pct, |v| {
            small(v, 20, 95, "must be an integer from 20 to 95")
        }),
        window: group.field("window", d.window, |v| {
            CompactWindow::read(v).ok_or("must be 200000, 400000, 1000000 or \"model\"")
        }),
    }
}

fn attachments(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Attachments {
    let mut group = Group::open(doc, "attachments", &["keepDays"], problems);
    let d = Attachments::default();
    Attachments {
        keep_days: group.field("keepDays", d.keep_days, |v| {
            small(v, 1, 30, "must be an integer from 1 to 30")
        }),
    }
}

fn terminal(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Terminal {
    let mut group = Group::open(doc, "terminal", &["engine", "theme"], problems);
    let d = Terminal::default();
    Terminal {
        engine: group.field("engine", d.engine, |v| {
            Engine::read(v).ok_or("must be xterm or ghostty")
        }),
        theme: group.field("theme", d.theme, |v| {
            TerminalTheme::read(v).ok_or("unknown theme")
        }),
    }
}

/// The settings of `doc`. A missing value is its default; a bad one is its default with a
/// warning. The warnings come in the order of [`SETTINGS_KEYS`].
pub(crate) fn settings_from(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Settings {
    let mut problems = Vec::new();
    let settings = read(doc, &mut problems);
    warnings.extend(problems.into_iter().map(|problem| problem.warning));
    settings
}

/// The settings of `doc` as [`settings_from`] reads them, if every value of it holds.
///
/// # Errors
///
/// `invalid` for the first value it cannot use, in the order of [`SETTINGS_KEYS`]; the detail
/// names its place and why, and holds no text of `doc`.
pub(super) fn settings_exact(doc: &Map<String, Value>) -> Result<Settings, ErrorBody> {
    let mut problems = Vec::new();
    let settings = read(doc, &mut problems);
    let Some(first) = problems.first() else {
        return Ok(settings);
    };
    let at = match first.key {
        Some(key) => format!("{}.{key}", first.group),
        None => first.group.to_owned(),
    };
    Err(invalid_field(&at, first.why))
}

/// Every setting of `doc`, each value it cannot use left at its default and added to `problems`.
fn read(doc: &Map<String, Value>, problems: &mut Vec<Problem>) -> Settings {
    Settings {
        models: models(doc, problems),
        remote_control: remote_control(doc, problems),
        permission_mode: mode(doc, problems),
        limits: limits(doc, problems),
        defaults: defaults(doc, problems),
        rules: rules(doc, problems),
        ui: ui(doc, problems),
        compaction: compaction(doc, problems),
        attachments: attachments(doc, problems),
        terminal: terminal(doc, problems),
        host: host(doc, problems),
        notifications: notifications(doc, problems),
    }
}

/// The settings as the top-level keys of `config.json`, every value written out.
pub(crate) fn settings_to(settings: &Settings) -> Map<String, Value> {
    // A struct of strings, numbers and maps with string keys always is a JSON object.
    match serde_json::to_value(settings) {
        Ok(Value::Object(object)) => object,
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests;
