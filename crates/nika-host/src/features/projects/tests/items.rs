//! Tests of the project list's `set_item` use case.

use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorCode};
use nika_kernel::ids::{PluginName, PluginState, ProjectKey};
use serde_json::json;

use crate::features::projects::{ItemChange, OsFolders, Projects, ProjectsSection};
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::ConfigDir;
use crate::shared::pipeline::conflict;

fn listed(dir: &ConfigDir) -> (Projects, ProjectKey) {
    let clock = Arc::new(FakeClock::new());
    let store = Arc::new(dir.store(vec![Arc::new(ProjectsSection)], clock.clone()));
    let projects = Projects::new(store, Arc::new(OsFolders), clock, None);
    let folder = dir.tmp.path().join("demo");
    std::fs::create_dir(&folder).unwrap();
    let key = projects.add(folder.to_str().unwrap()).unwrap().project.key;
    (projects, key)
}

fn plugin(state: Option<PluginState>) -> ItemChange {
    ItemChange::Plugin(PluginName::parse("p@m").unwrap(), state)
}

#[test]
fn pos_an_entry_that_is_there_changes_though_the_item_is_unfound() {
    let dir = ConfigDir::new();
    let (projects, key) = listed(&dir);
    projects
        .set_item(&key, &plugin(Some(PluginState::On)), None)
        .unwrap();

    let unfound = Some(ConflictReason::NotInstalled);
    let own = projects
        .set_item(&key, &plugin(Some(PluginState::Off)), unfound)
        .unwrap();

    assert_eq!(
        own.plugins.values().collect::<Vec<_>>(),
        [&PluginState::Off]
    );
    assert_eq!(projects.items(&key), Some(own));
}

#[test]
fn neg_an_unfound_item_gets_no_entry_and_an_unlisted_project_none() {
    let dir = ConfigDir::new();
    let (projects, key) = listed(&dir);
    let before = dir.config();
    let on = plugin(Some(PluginState::On));

    let answer = projects.set_item(&key, &on, Some(ConflictReason::NotInstalled));
    assert_eq!(answer, Err(conflict(ConflictReason::NotInstalled, None)));
    let unlisted = ProjectKey::parse("0123456789abcdef").unwrap();
    let answer = projects.set_item(&unlisted, &on, None).map_err(|e| e.code);

    assert_eq!(answer, Err(ErrorCode::NotFound));
    assert_eq!(dir.config(), before);
    assert_eq!(dir.doc()["perProject"], json!({}));
}
