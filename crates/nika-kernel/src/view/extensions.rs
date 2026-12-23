//! The shapes of commands, plugins and skills, and of what is switched on.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::{PluginName, PluginState, SkillName, SkillState};

/// A slash command or skill the user can type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRow {
    /// The name without the `/`; a plugin's is `<plugin>:<name>`.
    pub name: String,
    /// What it does.
    pub description: Option<String>,
    /// The arguments it takes.
    pub argument_hint: Option<String>,
    /// `builtin`, `user`, `project` or the plugin's name.
    pub source: String,
    /// It opens a dialog or picker of Claude's.
    pub dialog: bool,
}

/// An installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRow {
    /// `<plugin>@<marketplace>`.
    pub id: PluginName,
    /// Its version.
    pub version: Option<String>,
    /// It is installed for every project.
    pub user: bool,
    /// How it is installed for the project asked about.
    pub here: Option<InstallScope>,
    /// It is installed for another folder.
    pub other: bool,
}

/// How a plugin is installed for one folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallScope {
    /// For this user only.
    Local,
    /// For everyone who works in the folder.
    Project,
}

/// The states set for plugins and skills, at one level; a name that is absent is not set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemStates {
    /// The plugins.
    pub plugins: BTreeMap<PluginName, PluginState>,
    /// The skills.
    pub skills: BTreeMap<SkillName, SkillState>,
}

/// Where an effective state comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StateFrom {
    /// The global settings.
    Settings,
    /// The project's own config.
    Project,
}

/// The state that holds for one item, and where it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effective<S> {
    /// The state.
    pub state: S,
    /// The level that set it.
    pub from: StateFrom,
}

/// The states that hold in one project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveStates {
    /// The plugins.
    pub plugins: BTreeMap<PluginName, Effective<PluginState>>,
    /// The skills.
    pub skills: BTreeMap<SkillName, Effective<SkillState>>,
}

/// The states set for plugins and skills, as the list of plugins shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatesView {
    /// Those of the settings, for every project.
    pub settings: ItemStates,
    /// The project's own; `None` without a project.
    pub own: Option<ItemStates>,
    /// What holds in the project; `None` without one.
    pub effective: Option<EffectiveStates>,
}

/// What nika shows of one installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginInfo {
    /// `<plugin>@<marketplace>`.
    pub id: PluginName,
    /// How it is installed.
    pub installed: PluginRow,
    /// It has a manifest, `.claude-plugin/plugin.json`.
    pub manifest: bool,
    /// The manifest's name, else the plugin part of the id.
    pub name: String,
    /// The manifest's version.
    pub version: Option<String>,
    /// What it does.
    pub description: Option<String>,
    /// Who wrote it.
    pub author: Option<String>,
    /// What it brings.
    pub components: Components,
    /// The options it asks for, those that are not secret.
    pub options: Vec<PluginOption>,
    /// How many secret options it has; nothing else of them is kept.
    pub options_sensitive: u32,
    /// The options after the first 50, which are not looked at.
    pub options_more: u32,
}

/// What a plugin brings. Each count stops at 200.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Components {
    /// Its skills.
    pub skills: u32,
    /// Its commands.
    pub commands: u32,
    /// Its agents.
    pub agents: u32,
    /// It has hooks.
    pub hooks: bool,
    /// It has MCP servers.
    pub mcp: bool,
    /// It has LSP servers.
    pub lsp: bool,
}

/// An option a plugin asks the user for. The stored value is never read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginOption {
    /// Its key.
    pub key: String,
    /// What it takes.
    pub kind: OptionKind,
    /// Its title.
    pub title: Option<String>,
    /// What it is for.
    pub description: Option<String>,
    /// It must be given.
    pub required: bool,
    /// The value it has when none is given, as text.
    pub default: Option<String>,
    /// The values it may take, at most 20.
    pub choices: Vec<String>,
}

/// What an option takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    /// A text.
    String,
    /// A number.
    Number,
    /// Yes or no.
    Boolean,
    /// A folder.
    Directory,
    /// A file.
    File,
}

/// Where a skill comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillSource {
    /// Claude's folder.
    User,
    /// The project's `.claude`.
    Project,
    /// An installed plugin.
    Plugin,
}

/// One skill in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRow {
    /// The folder's name for a user or project skill; the name in the `/` menu for a plugin's.
    pub name: String,
    /// The name in the `/` menu, when the header gives another than the folder.
    pub menu_name: Option<String>,
    /// A state can be set for it.
    pub settable: bool,
    /// Where it comes from.
    pub sources: Vec<SkillSource>,
    /// The plugin that brings it.
    pub plugin: Option<PluginName>,
    /// What it does.
    pub description: Option<String>,
    /// The user can call it from the `/` menu.
    pub user_invocable: bool,
    /// Claude can call it itself.
    pub model_invocable: bool,
}

/// The header of one `SKILL.md`: the keys nika reads, cleaned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillHeader {
    /// Where the file is.
    pub source: SkillSource,
    /// `name`, `description`, `argument-hint`, `user-invocable` and
    /// `disable-model-invocation`, those that are there.
    pub fields: BTreeMap<String, String>,
}

/// Why a `SKILL.md` cannot be edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SkillReason {
    /// It is not there.
    Missing,
    /// Its lines end in more than one way.
    MixedLineEnds,
    /// It holds a character nika would remove from shown text.
    ControlCharacter,
    /// It is not UTF-8.
    NotUtf8,
    /// It is larger than nika reads.
    TooLarge,
    /// nika does not read it: a link, another owner or anything else.
    Refused,
}

/// What nika shows of one skill. Its `Debug` leaves the body out: it is the text of the user's
/// file.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillInfo {
    /// The row's name.
    pub name: String,
    /// Where it comes from.
    pub sources: Vec<SkillSource>,
    /// The plugin that brings it.
    pub plugin: Option<PluginName>,
    /// The header of each file.
    pub headers: Vec<SkillHeader>,
    /// The text of a project skill's `SKILL.md`, unchanged.
    pub body: Option<String>,
    /// Whether nika can save that text byte for byte; `None` for a skill with no project file.
    pub editable: Option<bool>,
    /// Why it cannot.
    pub reason: Option<SkillReason>,
}

impl fmt::Debug for SkillInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SkillInfo")
            .field("name", &self.name)
            .field("sources", &self.sources)
            .field("plugin", &self.plugin)
            .field("headers", &self.headers)
            .field("editable", &self.editable)
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

/// What a line of a diff is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffKind {
    /// It is in both texts.
    Same,
    /// It is in the new text only.
    Added,
    /// It is in the old text only.
    Removed,
}

/// One line of a diff, without its line end. Its `Debug` leaves the line out: it is a word of the
/// user's file.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    /// What it is.
    pub kind: DiffKind,
    /// The line.
    pub text: String,
    /// It is the last line of its text and has no line end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_newline: bool,
}

impl fmt::Debug for DiffLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiffLine")
            .field("kind", &self.kind)
            .field("no_newline", &self.no_newline)
            .finish_non_exhaustive()
    }
}

/// One run of changed lines with the lines around it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    /// The first line of the old text in the hunk, counted from 1. When the hunk has no line of
    /// the old text: the line it comes after.
    pub old_start: u32,
    /// As `old_start`, for the new text.
    pub new_start: u32,
    /// The lines.
    pub lines: Vec<DiffLine>,
}

/// What an edit of a project's skill would change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillPreview {
    /// The file, from the project's folder.
    pub file: String,
    /// The changes, cut so that the answer fits a frame.
    pub diff: Vec<DiffHunk>,
    /// What an apply of this preview sends back. It covers the whole new text.
    pub hash: String,
    /// The new text is not the file's.
    pub changed: bool,
    /// The lines of the diff that are left out.
    pub more: u32,
}

/// What an apply did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillApplied {
    /// The files written, from the project's folder.
    pub written: Vec<String>,
    /// The old file is kept in nika's state folder.
    pub backup: bool,
    /// What did not go as it should, although the file was written.
    pub notes: Vec<String>,
}

#[cfg(test)]
mod tests;
