//! `plugins.list` and `plugins.info`: the installed plugins, the states set for them and what
//! one of them brings.

use std::path::PathBuf;
use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::{PluginName, ProjectKey};
use nika_kernel::view::{ItemStates, PluginInfo, PluginRow, StatesView};
use serde_json::json;

use crate::features::extensions::domain::{Library, PluginError};
use crate::features::projects::Projects;
use crate::features::settings::{SettingsService, effective};
use crate::shared::pipeline::{conflict, refusal};

/// The use cases of plugins.
pub(crate) struct ExtensionsService {
    library: Arc<dyn Library>,
    projects: Arc<Projects>,
    settings: Arc<SettingsService>,
}

impl ExtensionsService {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 15 of E3.2 wires the plugins' ops")
    )]
    pub(crate) fn new(
        library: Arc<dyn Library>,
        projects: Arc<Projects>,
        settings: Arc<SettingsService>,
    ) -> Self {
        Self {
            library,
            projects,
            settings,
        }
    }

    /// The installed plugins and the states set for plugins and skills.
    ///
    /// # Errors
    ///
    /// `not_found` when no listed project has the key.
    pub(crate) fn plugins(
        &self,
        key: Option<&ProjectKey>,
    ) -> Result<(Vec<PluginRow>, StatesView), ErrorBody> {
        let (own, root) = self.project(key)?;
        let settings = self.settings.items();
        let effective = own.as_ref().map(|own| effective(&settings, own));
        let states = StatesView {
            settings,
            own,
            effective,
        };
        Ok((self.library.plugins(root.as_deref()), states))
    }

    /// What is shown of the plugin `id`.
    ///
    /// # Errors
    ///
    /// `not_found` for an unlisted key or a plugin that is not there, and `conflict` with
    /// `file-refused` for a manifest that is not read.
    pub(crate) fn plugin(
        &self,
        id: &PluginName,
        key: Option<&ProjectKey>,
    ) -> Result<PluginInfo, ErrorBody> {
        let (_, root) = self.project(key)?;
        self.library
            .plugin(id, root.as_deref())
            .map_err(|error| match error {
                PluginError::NotFound => refusal(ErrorCode::NotFound),
                PluginError::Refused(why) => {
                    conflict(ConflictReason::FileRefused, Some(json!({"why": why})))
                }
            })
    }

    /// The own states and the folder of the project of `key`; neither without a key. A project
    /// whose folder is gone has no folder.
    fn project(
        &self,
        key: Option<&ProjectKey>,
    ) -> Result<(Option<ItemStates>, Option<PathBuf>), ErrorBody> {
        let Some(key) = key else {
            return Ok((None, None));
        };
        let own = self
            .projects
            .items(key)
            .ok_or_else(|| refusal(ErrorCode::NotFound))?;
        Ok((Some(own), self.projects.root(key)))
    }
}
