//! The use cases of the project list: list, add and remove, and a project's own settings.
//!
//! A path is judged and the disk read before the store is asked; what depends on the list (a
//! duplicate, the cap) is decided inside the store's one update, so two adds at once can neither
//! pass the cap nor list one folder twice.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::ProjectKey;
use nika_kernel::text::{clean, display_path};
use nika_kernel::view::ItemStates;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::features::projects::domain::folders::{Folder, FolderError, FolderResolver};
use crate::features::projects::domain::items::ItemChange;
use crate::features::projects::domain::schema::{
    NAME_MAX, OwnChange, OwnSettings, PROJECTS_MAX, Project, ProjectConfig, ProjectsDoc,
    projects_from, projects_to,
};
use crate::shared::clock::{Clock, iso_now};
use crate::shared::config_doc::ConfigStore;
use crate::shared::pipeline::{conflict, invalid_field, refusal};

/// A project as it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProjectRow {
    pub(crate) key: ProjectKey,
    pub(crate) name: String,
    /// The real path, cleaned, with the home folder as `~`.
    pub(crate) dir: String,
}

/// The project list as it is shown, with what the store had to say about the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ListView {
    pub(crate) projects: Vec<ProjectRow>,
    pub(crate) warnings: Vec<String>,
    pub(crate) notices: Vec<&'static str>,
}

/// What an add gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Added {
    pub(crate) project: ProjectRow,
    /// `false` when the folder was listed already.
    pub(crate) added: bool,
}

/// The project list's use cases.
pub(crate) struct Projects {
    store: Arc<ConfigStore>,
    folders: Arc<dyn FolderResolver>,
    clock: Arc<dyn Clock>,
    /// The user's home folder, shown as `~`.
    home: Option<String>,
    /// One lock for each project whose files were written.
    write_locks: Mutex<HashMap<ProjectKey, Arc<Mutex<()>>>>,
}

impl Projects {
    pub(crate) fn new(
        store: Arc<ConfigStore>,
        folders: Arc<dyn FolderResolver>,
        clock: Arc<dyn Clock>,
        home: Option<String>,
    ) -> Self {
        Self {
            store,
            folders,
            clock,
            home,
            write_locks: Mutex::default(),
        }
    }

    /// The lock of the project of `key`, which every writer of its files holds from its first
    /// read to its last step. A writer that stopped in the middle left nothing to repair, so a
    /// poisoned lock is taken as it is.
    pub(crate) fn write_lock(&self, key: &ProjectKey) -> Arc<Mutex<()>> {
        let locks = self.write_locks.lock();
        let mut locks = locks.unwrap_or_else(PoisonError::into_inner);
        Arc::clone(locks.entry(key.clone()).or_default())
    }

    /// The listed projects, in the order they were added, and what was wrong with the file.
    pub(crate) fn list(&self) -> ListView {
        // Loaded before the notices are asked: this load may be the one that migrates.
        let loaded = self.store.load();
        ListView {
            projects: self
                .listed(&loaded.doc)
                .projects
                .iter()
                .map(|project| self.row(project))
                .collect(),
            warnings: loaded.warnings,
            notices: self.store.notices(),
        }
    }

    /// The folder of the project of `key`, as it is stored. `None` when no project has the key,
    /// or when what the stored path leads to now is not a folder with that key: it was moved
    /// away, cannot be used, or is a link to another folder. A stored network path is refused
    /// from its text, as [`add`](Self::add) refuses it.
    pub(crate) fn root(&self, key: &ProjectKey) -> Option<PathBuf> {
        let list = self.listed(&self.store.load().doc);
        let stored = list.projects.into_iter().find(|p| p.key == *key)?;
        let folder = self.folders.resolve(&stored.dir).ok()?;
        (folder.is_dir && folder.key == *key).then(|| PathBuf::from(stored.dir))
    }

    /// The states of plugins and skills the project of `key` sets for itself. `None` when no
    /// listed project has the key.
    pub(crate) fn items(&self, key: &ProjectKey) -> Option<ItemStates> {
        items_of(self.listed(&self.store.load().doc), key)
    }

    /// Sets or clears the state of one plugin or skill of the project of `key` and gives the
    /// project's own states as they then are. `unfound` says why nika cannot find the item. A
    /// config that sets nothing any more is removed.
    ///
    /// # Errors
    ///
    /// `not_found` when no listed project has the key, the errors of [`ItemChange::apply`] and
    /// those of [`ConfigStore::update`].
    pub(crate) fn set_item(
        &self,
        key: &ProjectKey,
        change: &ItemChange,
        unfound: Option<ConflictReason>,
    ) -> Result<ItemStates, ErrorBody> {
        let doc = self.store.update(&|doc| {
            let mut list = self.listed(doc);
            if !list.lists(key) {
                return Err(refusal(ErrorCode::NotFound));
            }
            let mut config = list.per_project.remove(key).unwrap_or_default();
            change.apply(&mut config.plugins, &mut config.skills, unfound)?;
            if config != ProjectConfig::default() {
                list.per_project.insert(key.clone(), config);
            }
            doc.extend(projects_to(&list));
            Ok(())
        })?;
        items_of(self.listed(&doc), key).ok_or_else(|| refusal(ErrorCode::Internal))
    }

    /// The key, name and stored folder of every listed project, in the order they were added. No
    /// folder is opened: the path is as it was stored, and [`root`](Self::root) checks one.
    pub(crate) fn listed_roots(&self) -> Vec<(ProjectKey, String, PathBuf)> {
        self.listed(&self.store.load().doc)
            .projects
            .into_iter()
            .map(|project| (project.key, project.name, PathBuf::from(project.dir)))
            .collect()
    }

    /// Lists the folder at `path`, unless it is listed already.
    ///
    /// # Errors
    ///
    /// `invalid` for a path that is not absolute, cannot be used, is no folder or is on the
    /// network; `not_found`; `conflict` with `limit` at [`PROJECTS_MAX`]; and the errors of
    /// [`ConfigStore::update`].
    pub(crate) fn add(&self, path: &str) -> Result<Added, ErrorBody> {
        let folder = self.folder(path)?;
        let project = Project {
            name: name_of(&folder.real, &folder.key),
            key: folder.key,
            dir: folder.real,
            added_at: Some(iso_now(self.clock.as_ref())),
        };
        let outcome = Cell::new(None);
        self.store.update(&|doc| {
            let mut list = self.listed(doc);
            if let Some(found) = list.projects.iter().find(|p| p.key == project.key) {
                outcome.set(Some((found.clone(), false)));
                return Ok(());
            }
            if list.projects.len() >= PROJECTS_MAX {
                let detail = json!({
                    "scope": "projects",
                    "running": list.projects.len(),
                    "max": PROJECTS_MAX,
                });
                return Err(conflict(ConflictReason::Limit, Some(detail)));
            }
            list.projects.push(project.clone());
            outcome.set(Some((project.clone(), true)));
            doc.extend(projects_to(&list));
            Ok(())
        })?;
        let (stored, added) = outcome
            .into_inner()
            .ok_or_else(|| refusal(ErrorCode::Internal))?;
        Ok(Added {
            project: self.row(&stored),
            added,
        })
    }

    /// Takes the project of `key` off the list, with its own config. The folder is not touched.
    ///
    /// # Errors
    ///
    /// `not_found` when no project has the key, and the errors of [`ConfigStore::update`].
    pub(crate) fn remove(&self, key: &ProjectKey) -> Result<(), ErrorBody> {
        self.store
            .update(&|doc| {
                let mut list = self.listed(doc);
                let before = list.projects.len();
                list.projects.retain(|project| project.key != *key);
                if list.projects.len() == before {
                    return Err(refusal(ErrorCode::NotFound));
                }
                list.per_project.remove(key);
                doc.extend(projects_to(&list));
                Ok(())
            })
            .map(drop)
    }

    /// The own settings of the project of `key`.
    ///
    /// # Errors
    ///
    /// `not_found` when no listed project has the key.
    pub(crate) fn settings(&self, key: &ProjectKey) -> Result<OwnSettings, ErrorBody> {
        let list = self.listed(&self.store.load().doc);
        if !list.lists(key) {
            return Err(refusal(ErrorCode::NotFound));
        }
        Ok(OwnSettings::of(list.per_project.get(key)))
    }

    /// Changes one of the project's own settings and gives them all as they then are. A config
    /// that sets nothing any more is removed.
    ///
    /// # Errors
    ///
    /// `not_found` when no listed project has the key, and the errors of
    /// [`ConfigStore::update`].
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a change is given away: the caller has no use for it after"
    )]
    pub(crate) fn set_settings(
        &self,
        key: &ProjectKey,
        change: OwnChange,
    ) -> Result<OwnSettings, ErrorBody> {
        let outcome = Cell::new(None);
        self.store.update(&|doc| {
            let mut list = self.listed(doc);
            if !list.lists(key) {
                return Err(refusal(ErrorCode::NotFound));
            }
            let mut config = list.per_project.remove(key).unwrap_or_default();
            change.apply(&mut config);
            outcome.set(Some(OwnSettings::of(Some(&config))));
            if config != ProjectConfig::default() {
                list.per_project.insert(key.clone(), config);
            }
            doc.extend(projects_to(&list));
            Ok(())
        })?;
        outcome
            .into_inner()
            .ok_or_else(|| refusal(ErrorCode::Internal))
    }

    /// The folder at `path`, if it can be listed. Nothing is asked of the disk for a path that is
    /// not absolute.
    fn folder(&self, path: &str) -> Result<Folder, ErrorBody> {
        if !Path::new(path).is_absolute() {
            return Err(invalid_field("path", "must be an absolute path"));
        }
        let folder = self.folders.resolve(path).map_err(|error| match error {
            FolderError::NotFound => refusal(ErrorCode::NotFound),
            FolderError::Unusable => invalid_field("path", "cannot be used"),
            FolderError::Network => invalid_field("path", "network folders are not supported"),
        })?;
        if folder.is_dir {
            Ok(folder)
        } else {
            Err(invalid_field("path", "must be a folder"))
        }
    }

    /// The list and the per-project config of a document the store gave, which holds only valid
    /// values: nothing of it is dropped here.
    fn listed(&self, doc: &Map<String, Value>) -> ProjectsDoc {
        let key_of = |dir: &str| self.folders.key_of(dir);
        projects_from(doc, &key_of, &mut Vec::new(), &mut Vec::new())
    }

    fn row(&self, project: &Project) -> ProjectRow {
        let home = self.home.as_deref().unwrap_or_default();
        ProjectRow {
            key: project.key.clone(),
            name: project.name.clone(),
            dir: display_path(&project.dir, home).unwrap_or_default(),
        }
    }
}

/// The own states of the project of `key` in `list`. `None` when no listed project has the key.
fn items_of(mut list: ProjectsDoc, key: &ProjectKey) -> Option<ItemStates> {
    if !list.lists(key) {
        return None;
    }
    let own = list.per_project.remove(key).unwrap_or_default();
    Some(ItemStates {
        plugins: own.plugins,
        skills: own.skills,
    })
}

/// The name of the project at `real`: its last part, else the whole path, else its key.
fn name_of(real: &str, key: &ProjectKey) -> String {
    let last = Path::new(real).file_name().and_then(|name| name.to_str());
    last.and_then(shown)
        .or_else(|| shown(real))
        .unwrap_or_else(|| key.as_str().to_owned())
}

/// `text` as a name is stored. It is cleaned twice, because a cut can leave a space at the end,
/// and the schema keeps only a name that cleaning leaves as it is.
fn shown(text: &str) -> Option<String> {
    clean(text, NAME_MAX).and_then(|cut| clean(&cut, NAME_MAX))
}
