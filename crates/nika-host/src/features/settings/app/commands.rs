//! `commands.list`: the slash commands a session of a project is offered.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{PluginName, PluginState, ProjectKey};
use nika_kernel::view::{CommandRow, ItemStates};

use crate::features::projects::Projects;
use crate::features::settings::app::SettingsService;
use crate::features::settings::domain::commands::CommandSource;
use crate::features::settings::domain::items::effective;
use crate::shared::pipeline::refusal;

/// The commands' use case.
pub(crate) struct CommandsService {
    source: Arc<dyn CommandSource>,
    projects: Arc<Projects>,
    settings: Arc<SettingsService>,
}

impl CommandsService {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 15 of E3.2 wires `commands.list`")
    )]
    pub(crate) fn new(
        source: Arc<dyn CommandSource>,
        projects: Arc<Projects>,
        settings: Arc<SettingsService>,
    ) -> Self {
        Self {
            source,
            projects,
            settings,
        }
    }

    /// The commands of the project of `key`, or of no project. A project whose folder is gone
    /// has none of its own.
    ///
    /// # Errors
    ///
    /// `not_found` when no listed project has the key.
    pub(crate) fn list(&self, key: Option<&ProjectKey>) -> Result<Vec<CommandRow>, ErrorBody> {
        let own = match key {
            Some(key) => self
                .projects
                .items(key)
                .ok_or_else(|| refusal(ErrorCode::NotFound))?,
            None => ItemStates::default(),
        };
        let root = key.and_then(|key| self.projects.root(key));
        let applied: Vec<PluginName> = effective(&self.settings.items(), &own)
            .plugins
            .into_iter()
            .filter(|(_, plugin)| plugin.state == PluginState::On)
            .map(|(name, _)| name)
            .collect();
        Ok(self.source.list(root.as_deref(), &applied))
    }
}
