//! The projects `agent.spawn` starts an agent in: those of the project list in `config.json`.

use std::path::PathBuf;
use std::sync::Arc;

use nika_kernel::ids::ProjectKey;

use crate::features::agents::domain::ProjectDirectory;
use crate::features::projects::Projects;

/// Finds a project's folder through the `projects` feature.
pub(crate) struct RegisteredProjects {
    projects: Arc<Projects>,
}

impl RegisteredProjects {
    pub(crate) const fn new(projects: Arc<Projects>) -> Self {
        Self { projects }
    }
}

impl ProjectDirectory for RegisteredProjects {
    fn root(&self, project: &ProjectKey) -> Option<PathBuf> {
        self.projects.root(project)
    }
}

/// The projects of the `config.json` in `config`, read with this machine's folders.
#[cfg(test)]
pub(crate) fn registered_over(
    config: &crate::shared::config_fixture::ConfigDir,
) -> RegisteredProjects {
    use crate::features::projects::{OsFolders, ProjectsSection};
    use crate::shared::clock::{Clock, SystemClock};

    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let store = config.store(vec![Arc::new(ProjectsSection)], Arc::clone(&clock));
    let projects = Projects::new(Arc::new(store), Arc::new(OsFolders), clock, None);
    RegisteredProjects::new(Arc::new(projects))
}

#[cfg(test)]
mod tests;
