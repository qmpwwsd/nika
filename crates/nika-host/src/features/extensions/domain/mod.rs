//! What the feature asks of the machine: the installed plugins and what one of them brings.

use std::path::Path;

use nika_kernel::ids::PluginName;
use nika_kernel::view::{PluginInfo, PluginRow};

/// Why a plugin gives no info.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PluginError {
    /// It is not installed, or has no folder in the cache.
    NotFound,
    /// Its manifest is not read; the word says why.
    Refused(&'static str),
}

/// The plugins of this machine. `root` is the folder of the project asked about.
pub(crate) trait Library: Send + Sync {
    /// The installed plugins, by id.
    fn plugins(&self, root: Option<&Path>) -> Vec<PluginRow>;

    /// What is shown of the plugin `id`.
    fn plugin(&self, id: &PluginName, root: Option<&Path>) -> Result<PluginInfo, PluginError>;
}
