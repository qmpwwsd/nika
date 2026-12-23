//! Where the slash commands a session is offered are read from.

use std::path::Path;

use nika_kernel::ids::PluginName;
use nika_kernel::view::CommandRow;

/// Where the commands are read from.
pub(crate) trait CommandSource: Send + Sync {
    /// The commands, in the order they are offered, of the project in `root` (`None`: of no
    /// project), for which the plugins of `applied` are switched on.
    fn list(&self, root: Option<&Path>, applied: &[PluginName]) -> Vec<CommandRow>;
}
