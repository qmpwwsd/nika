//! The use cases of the project list: list, add and remove.
//!
//! A path is judged and the disk read before the store is asked; what depends on the list (a
//! duplicate, the cap) is decided inside the store's one update, so two adds at once can neither
//! pass the cap nor list one folder twice.

use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::ProjectKey;
use nika_kernel::text::{clean, display_path};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::features::projects::domain::folders::{Folder, FolderError, FolderResolver};
use crate::features::projects::domain::schema::{
    NAME_MAX, PROJECTS_MAX, Project, ProjectsDoc, projects_from, projects_to,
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
        }
    }

    /// The listed projects, in the order they were added.
    pub(crate) fn list(&self) -> Vec<ProjectRow> {
        let doc = self.store.load().doc;
        self.listed(&doc)
            .projects
            .iter()
            .map(|project| self.row(project))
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
