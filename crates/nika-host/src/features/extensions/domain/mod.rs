//! What the feature asks of the machine: the installed plugins, what one of them brings, the
//! skills and the text of a project's skill.

use std::path::Path;

use nika_kernel::ids::PluginName;
use nika_kernel::view::{PluginInfo, PluginRow, SkillHeader, SkillReason, SkillRow};

/// A skill as it is listed, with what its info needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SkillEntry {
    /// The row.
    pub row: SkillRow,
    /// The project's folder of a project skill that can be set. It never goes into an answer.
    pub folder: Option<String>,
    /// The header of each file of the row.
    pub headers: Vec<SkillHeader>,
}

/// Why a plugin gives no info.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginError {
    /// It is not installed, or has no folder in the cache.
    NotFound,
    /// Its manifest is not read; the word says why.
    Refused(&'static str),
}

/// The plugins and skills of this machine. `root` is the folder of the project asked about.
pub(crate) trait Library: Send + Sync {
    /// The installed plugins, by id.
    fn plugins(&self, root: Option<&Path>) -> Vec<PluginRow>;

    /// What is shown of the plugin `id`.
    fn plugin(&self, id: &PluginName, root: Option<&Path>) -> Result<PluginInfo, PluginError>;

    /// The skills, in the order they are shown.
    fn skills(&self, root: Option<&Path>) -> Vec<SkillEntry>;

    /// The `SKILL.md` of the folder `folder` of the project in `root`, unchanged; an error when
    /// nika cannot read it or could not save it byte for byte.
    fn skill_text(&self, root: &Path, folder: &str) -> Result<String, SkillReason>;
}
