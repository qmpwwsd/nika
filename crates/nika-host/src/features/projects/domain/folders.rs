//! What a path the user gave leads to, and the port that finds out.

use nika_kernel::ids::ProjectKey;

/// What is at the path the user gave, links resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folder {
    /// The real path.
    pub(crate) real: String,
    /// The key of the real path.
    pub(crate) key: ProjectKey,
    /// A folder is there, not a file.
    pub(crate) is_dir: bool,
}

/// Why a path leads to nothing nika can list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FolderError {
    /// Nothing is there.
    NotFound,
    /// It cannot be read, or its real path is not Unicode.
    Unusable,
    /// The path, as given or once resolved, is on another machine.
    Network,
}

/// Finds what a path leads to.
pub(crate) trait FolderResolver: Send + Sync {
    /// The folder at `path`, which is absolute.
    fn resolve(&self, path: &str) -> Result<Folder, FolderError>;

    /// The key of the project at `dir`, a real path as it was stored. Reads no disk.
    fn key_of(&self, dir: &str) -> Option<ProjectKey>;
}
