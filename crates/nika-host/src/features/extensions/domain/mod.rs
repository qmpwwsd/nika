//! What the feature asks of the machine: the installed plugins, what one of them brings, the
//! skills, the text of a project's skill, and the files an edit of it reads and writes.

use std::path::Path;

use nika_kernel::ids::{PluginName, ProjectKey};
use nika_kernel::view::{PluginInfo, PluginRow, SkillHeader, SkillReason, SkillRow};

pub(crate) mod diff;
pub(crate) mod edit;

/// What a text of a skill was found to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Judged {
    /// Why nika could not keep it byte for byte.
    pub reason: Option<SkillReason>,
    /// It has a closed header with a description.
    pub has_description: bool,
}

/// Why a file of a project is not read or written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileRefusal {
    /// A link is in the way.
    Link,
    /// A single regular file was expected.
    NotRegular,
    /// A folder was expected.
    NotAFolder,
    /// It belongs to another user.
    ForeignOwner,
    /// Other users can write to a folder.
    LooseMode,
    /// It is larger than nika reads or keeps.
    TooLarge,
    /// What is at the path is not what was read or written there.
    Escaped,
    /// A name nika does not read or write.
    BadName,
}

/// Why a read, a write or a backup did not work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadProblem {
    /// It is not there.
    Missing,
    /// nika refuses it.
    Refused(FileRefusal),
    /// Anything else.
    Unavailable,
}

/// The files an edit of a project's skill touches. `root` is the project's folder, `rel` the
/// file from it.
pub(crate) trait ProjectFiles: Send + Sync {
    /// What `text` is.
    fn judge(&self, text: &str) -> Judged;

    /// The digest of `bytes`, as text.
    fn digest(&self, bytes: &[u8]) -> String;

    /// The file, at most [`edit::TEXT_MAX`] bytes of it.
    fn read(&self, root: &Path, rel: &str) -> Result<Vec<u8>, ReadProblem>;

    /// Keeps `bytes` as the file `rel` in a new backup set of the project, whose name it gives.
    fn backup(&self, key: &ProjectKey, rel: &str, bytes: &[u8]) -> Result<String, ReadProblem>;

    /// Removes the backup set `set`.
    fn drop_backup(&self, key: &ProjectKey, set: &str) -> Result<(), ReadProblem>;

    /// Replaces the file with `bytes`.
    fn write(&self, root: &Path, rel: &str, bytes: &[u8]) -> Result<(), ReadProblem>;

    /// Removes the project's oldest backup sets past those that are kept, never `current`.
    fn prune(&self, key: &ProjectKey, current: &str) -> Result<(), ReadProblem>;
}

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
