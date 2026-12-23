//! The plugins' and skills' use cases: the installed plugins and the skills, the states set for
//! them, what one of them brings and the text of a project's skill.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::{PluginName, ProjectKey};
use nika_kernel::view::{ItemStates, PluginInfo, PluginRow, SkillInfo, SkillRow, StatesView};
use serde_json::json;

use crate::features::extensions::domain::{Library, PluginError, ProjectFiles};
use crate::features::projects::{ItemChange, Projects};
use crate::features::settings::{SettingsService, effective};
use crate::shared::pipeline::{conflict, refusal};

mod edit;

pub(crate) use edit::EditError;

/// The use cases of plugins and skills.
pub(crate) struct ExtensionsService {
    library: Arc<dyn Library>,
    projects: Arc<Projects>,
    settings: Arc<SettingsService>,
    files: Arc<dyn ProjectFiles>,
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
        files: Arc<dyn ProjectFiles>,
    ) -> Self {
        Self {
            library,
            projects,
            settings,
            files,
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
        Ok((self.library.plugins(root.as_deref()), self.states(own)))
    }

    /// The skills and the states set for plugins and skills.
    ///
    /// # Errors
    ///
    /// `not_found` when no listed project has the key.
    pub(crate) fn skills(
        &self,
        key: Option<&ProjectKey>,
    ) -> Result<(Vec<SkillRow>, StatesView), ErrorBody> {
        let (own, root) = self.project(key)?;
        let entries = self.library.skills(root.as_deref());
        let rows = entries.into_iter().map(|entry| entry.row).collect();
        Ok((rows, self.states(own)))
    }

    /// What is shown of one skill: the user's or project's of the folder `name`, or the one
    /// `plugin` lists as `name`.
    ///
    /// # Errors
    ///
    /// `not_found` for an unlisted key or a skill that is not listed.
    pub(crate) fn skill(
        &self,
        name: &str,
        plugin: Option<&PluginName>,
        key: Option<&ProjectKey>,
    ) -> Result<SkillInfo, ErrorBody> {
        let (_, root) = self.project(key)?;
        // A row that cannot be set shows a cleaned name, which names no folder.
        let is_asked = |row: &SkillRow| match plugin {
            None => row.settable && row.plugin.is_none(),
            Some(id) => row.plugin.as_ref() == Some(id),
        };
        let entry = self
            .library
            .skills(root.as_deref())
            .into_iter()
            .find(|entry| entry.row.name == name && is_asked(&entry.row))
            .ok_or_else(|| refusal(ErrorCode::NotFound))?;
        let text = match (root, entry.folder) {
            (Some(root), Some(folder)) => Some(self.library.skill_text(&root, &folder)),
            _ => None,
        };
        let editable = text.as_ref().map(Result::is_ok);
        let (body, reason) = match text {
            Some(Ok(body)) => (Some(body), None),
            Some(Err(reason)) => (None, Some(reason)),
            None => (None, None),
        };
        Ok(SkillInfo {
            name: entry.row.name,
            sources: entry.row.sources,
            plugin: entry.row.plugin,
            headers: entry.headers,
            body,
            editable,
            reason,
        })
    }

    /// Sets or clears the state of one plugin or skill, for the project of `key` or for every
    /// project, and gives the states as they then are. It writes nika's `config.json` only.
    ///
    /// # Errors
    ///
    /// `not_found` for an unlisted key, `conflict` for a new state of an item nika cannot find,
    /// and the errors of [`Projects::set_item`] and [`SettingsService::set_item`].
    pub(crate) fn set_item(
        &self,
        key: Option<&ProjectKey>,
        change: &ItemChange,
    ) -> Result<StatesView, ErrorBody> {
        let (_, root) = self.project(key)?;
        // Looked for before the store is asked: its lock is not held over Claude's folder. The
        // store judges again what has a state at that moment.
        let unfound = self.unfound(change, root.as_deref());
        let own = if let Some(key) = key {
            Some(self.projects.set_item(key, change, unfound)?)
        } else {
            self.settings.set_item(change, unfound)?;
            None
        };
        Ok(self.states(own))
    }

    /// Why nika cannot find the item that `change` sets a state for: a plugin of any scope, or a
    /// user skill and, with `root`, a skill of that project. `None` when it is found, and for a
    /// clear, which looks for nothing.
    fn unfound(&self, change: &ItemChange, root: Option<&Path>) -> Option<ConflictReason> {
        match change {
            ItemChange::Plugin(id, Some(_)) => {
                let installed = self.library.plugins(root).iter().any(|row| row.id == *id);
                (!installed).then_some(ConflictReason::NotInstalled)
            }
            ItemChange::Skill(name, Some(_)) => {
                let mut of_a_plugin = false;
                for entry in self.library.skills(root) {
                    if entry.row.name != name.as_str() {
                        continue;
                    }
                    if entry.row.settable && entry.row.plugin.is_none() {
                        return None;
                    }
                    of_a_plugin |= entry.row.plugin.is_some();
                }
                Some(if of_a_plugin {
                    ConflictReason::PluginSkill
                } else {
                    ConflictReason::SkillMissing
                })
            }
            ItemChange::Plugin(_, None) | ItemChange::Skill(_, None) => None,
        }
    }

    /// The states of the settings, those of a project and what holds there.
    fn states(&self, own: Option<ItemStates>) -> StatesView {
        let settings = self.settings.items();
        let effective = own.as_ref().map(|own| effective(&settings, own));
        StatesView {
            settings,
            own,
            effective,
        }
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
