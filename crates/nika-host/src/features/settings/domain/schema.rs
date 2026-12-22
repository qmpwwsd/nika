//! The global settings of `config.json`: their shapes, their defaults and the check of each
//! value. A bad value gives way to its default with one warning; the rest is kept.

use std::collections::BTreeMap;

use nika_kernel::ids::{
    ModelId, ModelRole, PermissionMode, PluginName, PluginState, RcPrefix, SkillName, SkillState,
    TemplateName,
};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

use crate::shared::fields;

/// The top-level keys of the settings, in the order they are written.
pub(crate) const SETTINGS_KEYS: [&str; 10] = [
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
];

const NOT_A_BOOL: &str = "must be true or false";

/// A closed choice of the settings: its wire names, read and written.
macro_rules! wire {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum $name {
            $($variant),+
        }

        impl $name {
            fn read(value: &Value) -> Option<Self> {
                match value.as_str()? {
                    $($wire => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(match self {
                    $(Self::$variant => $wire),+
                })
            }
        }
    };
}

wire! {
    /// The colours of the page.
    Theme { System => "system", Light => "light", Dark => "dark" }
}

wire! {
    /// The sidebar, whole or as a rail of icons.
    Sidebar { Full => "full", Rail => "rail" }
}

wire! {
    /// What draws the terminal.
    Engine { Xterm => "xterm", Ghostty => "ghostty" }
}

wire! {
    /// The colours of the terminal.
    TerminalTheme {
        Nika => "nika",
        CatppuccinLatte => "catppuccin-latte",
        CatppuccinFrappe => "catppuccin-frappe",
        CatppuccinMacchiato => "catppuccin-macchiato",
        CatppuccinMocha => "catppuccin-mocha",
        TokyoNightNight => "tokyo-night-night",
        TokyoNightStorm => "tokyo-night-storm",
        TokyoNightMoon => "tokyo-night-moon",
        TokyoNightDay => "tokyo-night-day",
    }
}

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
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            single_key_shortcuts: true,
            sidebar: Sidebar::Full,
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
        }
    }
}

/// One object of the document, read field by field.
struct Group<'a> {
    name: &'static str,
    object: Option<&'a Map<String, Value>>,
    warnings: &'a mut Vec<String>,
}

impl<'a> Group<'a> {
    /// The group `name` of `doc`, whose keys are `keys`.
    fn open(
        doc: &'a Map<String, Value>,
        name: &'static str,
        keys: &[&str],
        warnings: &'a mut Vec<String>,
    ) -> Self {
        let value = doc.get(name);
        let object = value.and_then(Value::as_object);
        match object {
            Some(object) => fields::unknown_keys(object, keys, name, warnings),
            None if value.is_some() => {
                warnings.push(format!("{name}: must be an object; defaults used"));
            }
            None => {}
        }
        Self {
            name,
            object,
            warnings,
        }
    }

    /// The value of `key` as `check` reads it, or `default`.
    fn field<T>(
        &mut self,
        key: &str,
        default: T,
        check: impl FnOnce(&Value) -> Result<T, &'static str>,
    ) -> T {
        let Some(value) = self.object.and_then(|object| object.get(key)) else {
            return default;
        };
        check(value).unwrap_or_else(|why| {
            let name = self.name;
            self.warnings
                .push(format!("{name}.{key}: {why}; default used"));
            default
        })
    }

    /// The map of names to states at `key`, empty when it cannot be used.
    fn items<N: Ord, S>(
        &mut self,
        key: &str,
        name: impl Fn(&str) -> Option<N>,
        state: impl Fn(&str) -> Option<S>,
    ) -> BTreeMap<N, S> {
        let Some(value) = self.object.and_then(|object| object.get(key)) else {
            return BTreeMap::new();
        };
        let at = format!("{}.{key}", self.name);
        fields::item_map(value, name, state, &at, self.warnings).unwrap_or_else(|error| {
            let instead = match error {
                fields::ItemsError::NotObject => "default used",
                fields::ItemsError::TooMany => "dropped",
            };
            self.warnings
                .push(format!("{at}: {}; {instead}", error.why()));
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

fn models(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Models {
    let keys = ModelRole::ALL.map(ModelRole::as_str);
    let mut group = Group::open(doc, "models", &keys, warnings);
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

fn remote_control(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> RemoteControl {
    let mut group = Group::open(doc, "remoteControl", &["enabled", "prefix"], warnings);
    RemoteControl {
        enabled: group.field("enabled", false, bool_of),
        prefix: group.field("prefix", None, prefix),
    }
}

/// The one setting that is not in a group.
fn mode(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> PermissionMode {
    let Some(value) = doc.get("permissionMode") else {
        return PermissionMode::Default;
    };
    fields::permission_mode(value).unwrap_or_else(|why| {
        warnings.push(format!("permissionMode: {why}; default used"));
        PermissionMode::Default
    })
}

fn limits(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Limits {
    let mut group = Group::open(doc, "limits", &["maxAgents"], warnings);
    Limits {
        max_agents: group.field(
            "maxAgents",
            Limits::default().max_agents,
            fields::max_agents,
        ),
    }
}

fn defaults(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Defaults {
    let mut group = Group::open(doc, "defaults", &["plugins", "skills"], warnings);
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

fn rules(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Rules {
    let mut group = Group::open(doc, "rules", &["localTemplate"], warnings);
    Rules {
        local_template: group.field("localTemplate", None, template),
    }
}

fn ui(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Ui {
    let keys = ["theme", "singleKeyShortcuts", "sidebar"];
    let mut group = Group::open(doc, "ui", &keys, warnings);
    let d = Ui::default();
    Ui {
        theme: group.field("theme", d.theme, |v| {
            Theme::read(v).ok_or("must be system, light or dark")
        }),
        single_key_shortcuts: group.field("singleKeyShortcuts", d.single_key_shortcuts, bool_of),
        sidebar: group.field("sidebar", d.sidebar, |v| {
            Sidebar::read(v).ok_or("must be full or rail")
        }),
    }
}

fn compaction(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Compaction {
    let mut group = Group::open(doc, "compaction", &["enabled", "pct", "window"], warnings);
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

fn attachments(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Attachments {
    let mut group = Group::open(doc, "attachments", &["keepDays"], warnings);
    let d = Attachments::default();
    Attachments {
        keep_days: group.field("keepDays", d.keep_days, |v| {
            small(v, 1, 30, "must be an integer from 1 to 30")
        }),
    }
}

fn terminal(doc: &Map<String, Value>, warnings: &mut Vec<String>) -> Terminal {
    let mut group = Group::open(doc, "terminal", &["engine", "theme"], warnings);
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
    Settings {
        models: models(doc, warnings),
        remote_control: remote_control(doc, warnings),
        permission_mode: mode(doc, warnings),
        limits: limits(doc, warnings),
        defaults: defaults(doc, warnings),
        rules: rules(doc, warnings),
        ui: ui(doc, warnings),
        compaction: compaction(doc, warnings),
        attachments: attachments(doc, warnings),
        terminal: terminal(doc, warnings),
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
