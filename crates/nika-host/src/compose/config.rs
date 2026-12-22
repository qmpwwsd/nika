//! The store of `config.json` as the host builds it: the one place that gives it the features'
//! sections.

use std::sync::Arc;

use nika_platform::paths::Paths;
use nika_platform::user::Owner;

use crate::features::projects::ProjectsSection;
use crate::features::settings::SettingsSection;
use crate::shared::clock::Clock;
use crate::shared::config_doc::{ConfigStore, FileState, Loaded};
use crate::shared::log::{HostLog, LogEvent};

/// The store with the sections of the settings and of the projects, in the order they are written.
fn store(paths: &Paths, owner: Owner, clock: Arc<dyn Clock>) -> ConfigStore {
    ConfigStore::new(
        paths,
        owner,
        vec![Arc::new(SettingsSection), Arc::new(ProjectsSection)],
        clock,
    )
}

/// Builds the store and reads the file once, so that a 0.x file is carried over when the host
/// starts, and says in the log what it did. Only a host that won its claim may call it: the read
/// can rewrite the user's file.
pub(super) fn start(
    paths: &Paths,
    owner: Owner,
    clock: Arc<dyn Clock>,
    log: &HostLog,
) -> Arc<ConfigStore> {
    let store = Arc::new(store(paths, owner, clock));
    let Loaded {
        state, warnings, ..
    } = store.load();
    if let FileState::Migrated { dropped, .. } = state {
        log.write(LogEvent::ConfigMigrated { dropped });
    }
    if !warnings.is_empty() {
        log.write(LogEvent::ConfigWarnings {
            count: warnings.len(),
        });
    }
    store
}

#[cfg(test)]
mod tests;
