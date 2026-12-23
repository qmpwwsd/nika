//! `RegisteredProjects` over real temp folders and a real store.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use nika_kernel::ids::ProjectKey;
use nika_platform::paths::real_path;

use super::{RegisteredProjects, registered_over};
use crate::features::agents::domain::ProjectDirectory;
use crate::shared::config_fixture::ConfigDir;

/// A folder `name` of the temp folder.
fn folder(setup: &ConfigDir, name: &str) -> PathBuf {
    let folder = setup.tmp.path().join(name);
    fs::create_dir(&folder).unwrap();
    folder
}

/// Lists `folder` and gives its key.
fn add(registered: &RegisteredProjects, folder: &std::path::Path) -> ProjectKey {
    let added = registered.projects.add(folder.to_str().unwrap()).unwrap();
    added.project.key
}

#[test]
fn pos_registered_projects_finds_an_added_project() {
    let setup = ConfigDir::new();
    let demo = folder(&setup, "demo");
    let registered = registered_over(&setup);

    let key = add(&registered, &demo);

    assert_eq!(registered.root(&key), Some(real_path(&demo).unwrap()));
}

#[test]
fn neg_registered_projects_misses_unknown_removed_and_moved_projects() {
    let setup = ConfigDir::new();
    let registered = registered_over(&setup);
    let unknown = ProjectKey::parse("1111111111111111").unwrap();
    assert_eq!(registered.root(&unknown), None, "unknown");

    let removed = add(&registered, &folder(&setup, "removed"));
    registered.projects.remove(&removed).unwrap();
    assert_eq!(registered.root(&removed), None, "removed");

    let demo = folder(&setup, "demo");
    let key = add(&registered, &demo);
    fs::rename(&demo, setup.tmp.path().join("away")).unwrap();
    assert_eq!(registered.root(&key), None, "renamed away");

    // A link where the folder was leads to another folder, whose key is another.
    let other = folder(&setup, "other");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other, &demo).unwrap();
    #[cfg(windows)]
    nika_platform::testing::windows::make_junction(&demo, &other).unwrap();
    assert_eq!(registered.root(&key), None, "replaced by a link");
}

#[test]
fn neg_a_file_where_the_folder_was_is_no_project() {
    let setup = ConfigDir::new();
    let registered = registered_over(&setup);
    let demo = folder(&setup, "demo");
    let key = add(&registered, &demo);

    fs::remove_dir(&demo).unwrap();
    fs::write(&demo, "x").unwrap();

    assert_eq!(registered.root(&key), None);
}

#[test]
fn pos_a_new_reader_of_the_same_file_finds_the_project() {
    let setup = ConfigDir::new();
    let demo = folder(&setup, "demo");
    let key = add(&registered_over(&setup), &demo);

    let other = Arc::new(registered_over(&setup));

    assert_eq!(other.root(&key), Some(real_path(&demo).unwrap()));
}
