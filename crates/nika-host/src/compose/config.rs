//! The store of `config.json` as the host builds it: the one place that gives it the features'
//! sections.

#[cfg(feature = "test-fakes")]
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(feature = "test-fakes")]
use nika_kernel::ids::ProjectKey;
use nika_platform::paths::Paths;
use nika_platform::user::Owner;

#[cfg(feature = "test-fakes")]
use crate::HostError;
#[cfg(feature = "test-fakes")]
use crate::features::projects::Projects;
use crate::features::projects::ProjectsSection;
use crate::features::settings::SettingsSection;
use crate::shared::clock::Clock;
use crate::shared::config_doc::{ConfigStore, FileState, Loaded};
use crate::shared::log::{HostLog, LogEvent, OnWriteFailed, write_failures};

/// The store with the sections of the settings and of the projects, in the order they are written.
fn store(
    paths: &Paths,
    owner: Owner,
    clock: Arc<dyn Clock>,
    on_failed: OnWriteFailed,
) -> ConfigStore {
    ConfigStore::new(
        paths,
        owner,
        vec![Arc::new(SettingsSection), Arc::new(ProjectsSection)],
        clock,
        on_failed,
    )
}

/// Builds the store and reads the file once, so that a 0.x file is carried over when the host
/// starts, and says in the log what it did. Only a host that won its claim may call it: the read
/// can rewrite the user's file.
pub(super) fn start(
    paths: &Paths,
    owner: Owner,
    clock: Arc<dyn Clock>,
    log: &Arc<HostLog>,
) -> Arc<ConfigStore> {
    let on_failed = write_failures(Arc::clone(log));
    let store = Arc::new(store(paths, owner, clock, on_failed));
    let Loaded {
        state,
        warnings,
        remembered,
        ..
    } = store.load();
    if let FileState::Migrated { dropped, .. } = state {
        log.write(LogEvent::ConfigMigrated { dropped });
    }
    // What an earlier host's migration still has to tell was logged by that host.
    if warnings.len() > remembered {
        log.write(LogEvent::ConfigWarnings {
            count: warnings.len() - remembered,
        });
    }
    store
}

/// Adds the projects a test seeds the host with to the list, as `projects.add` does. A folder
/// that is listed already is no error. A seed that is refused, or whose key is not the one its
/// folder has, stops the start.
#[cfg(feature = "test-fakes")]
pub(super) fn seed(seeds: &[(ProjectKey, PathBuf)], projects: &Projects) -> Result<(), HostError> {
    for (key, root) in seeds {
        let added = root.to_str().and_then(|root| projects.add(root).ok());
        if added.is_none_or(|added| added.project.key != *key) {
            return Err(HostError::BadSeed(key.clone()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
