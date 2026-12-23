//! Tests of the project list's use cases, over a store in a temp folder and folders that are
//! only in memory.

use std::collections::HashMap;
#[cfg(unix)]
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{ModelId, ModelRole, PermissionMode, ProjectKey};
use nika_platform::paths::project_key_for;
use serde_json::{Map, Value, json};

use crate::features::projects::app::{Added, Projects};
use crate::features::projects::domain::folders::{Folder, FolderError, FolderResolver};
use crate::features::projects::domain::schema::{OwnChange, OwnSettings};
use crate::features::projects::infra::section::ProjectsSection;
use crate::shared::clock::Clock;
use crate::shared::config_fixture::ConfigDir as Setup;
use crate::shared::demo_project;
use crate::shared::pipeline::invalid_field;

/// Stands at one moment: 2001-09-09T01:46:40.000Z.
struct Still;

impl Clock for Still {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn unix_ms(&self) -> u64 {
        1_000_000_000_000
    }
}

/// The folders of the tests; a path that is not here is missing.
#[derive(Default)]
struct FakeFolders(HashMap<String, Result<Folder, FolderError>>);

impl FakeFolders {
    fn with(mut self, path: &str, real: &str, is_dir: bool) -> Self {
        let folder = Folder {
            real: real.to_owned(),
            key: key_of(real),
            is_dir,
        };
        self.0.insert(path.to_owned(), Ok(folder));
        self
    }

    fn dir(self, path: &str) -> Self {
        self.with(path, path, true)
    }

    fn failing(mut self, path: &str, error: FolderError) -> Self {
        self.0.insert(path.to_owned(), Err(error));
        self
    }
}

impl FolderResolver for FakeFolders {
    fn resolve(&self, path: &str) -> Result<Folder, FolderError> {
        self.0
            .get(path)
            .cloned()
            .unwrap_or(Err(FolderError::NotFound))
    }

    fn key_of(&self, dir: &str) -> Option<ProjectKey> {
        project_key_for(Path::new(dir)).ok()
    }
}

fn key_of(dir: &str) -> ProjectKey {
    project_key_for(Path::new(dir)).unwrap()
}

/// The folder `name` beside the demo project.
fn beside(name: &str) -> String {
    demo_project::sibling(name).0
}

/// The folder that holds the demo project.
fn parent() -> &'static str {
    if cfg!(windows) { r"C:\work" } else { "/work" }
}

impl Setup {
    fn over(&self, folders: impl FolderResolver + 'static, home: Option<&str>) -> Projects {
        let store = self.store(vec![Arc::new(ProjectsSection)], Arc::new(Still));
        Projects::new(
            Arc::new(store),
            Arc::new(folders),
            Arc::new(Still),
            home.map(str::to_owned),
        )
    }

    /// Writes a version 2 file that lists the folders `p0` to `p<count - 1>`.
    fn listed(&self, count: usize) {
        let projects: Vec<Value> = (0..count)
            .map(|n| {
                let dir = beside(&format!("p{n}"));
                json!({"key": key_of(&dir), "dir": dir, "name": format!("p{n}")})
            })
            .collect();
        let doc = json!({"version": 2, "projects": projects, "perProject": {}});
        self.write_config(doc.to_string().as_bytes());
    }
}

fn demo() -> FakeFolders {
    FakeFolders::default().dir(demo_project::DIR)
}

fn limit() -> (ErrorCode, Option<String>, Option<Value>) {
    let detail = json!({"scope": "projects", "running": 100, "max": 100});
    (ErrorCode::Conflict, Some("limit".to_owned()), Some(detail))
}

fn parts(error: ErrorBody) -> (ErrorCode, Option<String>, Option<Value>) {
    (error.code, error.reason, error.detail)
}

#[test]
fn pos_listed_roots_are_the_keys_names_and_stored_folders_in_order() {
    let setup = Setup::new();
    setup.listed(2);
    // No folder is there to open: what is stored is given as it is.
    let projects = setup.over(FakeFolders::default(), None);

    let listed = projects.listed_roots();

    let expected: Vec<_> = (0..2)
        .map(|n| {
            let dir = beside(&format!("p{n}"));
            (key_of(&dir), format!("p{n}"), PathBuf::from(dir))
        })
        .collect();
    assert_eq!(listed, expected);
}

#[test]
fn neg_no_project_or_a_broken_file_lists_no_root() {
    let setup = Setup::new();
    let projects = setup.over(demo(), None);
    assert_eq!(projects.listed_roots().len(), 0);
    setup.write_config(b"not json");
    assert_eq!(projects.listed_roots().len(), 0);
}

#[test]
fn pos_root_is_the_stored_folder_of_a_listed_project() {
    let setup = Setup::new();
    let projects = setup.over(demo(), None);
    projects.add(demo_project::DIR).unwrap();

    let root = projects.root(&demo_project::key());

    assert_eq!(root, Some(PathBuf::from(demo_project::DIR)));
}

#[test]
fn neg_root_is_none_for_every_folder_error_and_for_another_folder() {
    let setup = Setup::new();
    setup.over(demo(), None).add(demo_project::DIR).unwrap();
    let key = demo_project::key();

    for error in [
        FolderError::NotFound,
        FolderError::Unusable,
        FolderError::Network,
    ] {
        let projects = setup.over(
            FakeFolders::default().failing(demo_project::DIR, error),
            None,
        );
        assert_eq!(projects.root(&key), None, "{error:?}");
    }
    let a_file = FakeFolders::default().with(demo_project::DIR, demo_project::DIR, false);
    assert_eq!(setup.over(a_file, None).root(&key), None, "a file");
    let elsewhere = FakeFolders::default().with(demo_project::DIR, &beside("other"), true);
    assert_eq!(setup.over(elsewhere, None).root(&key), None, "another key");
}

#[test]
fn pos_add_lists_and_removes() {
    let setup = Setup::new();
    let projects = setup.over(demo(), None);

    let added = projects.add(demo_project::DIR).unwrap();

    assert!(added.added);
    assert_eq!(added.project.key, demo_project::key());
    assert_eq!(added.project.name, "demo");
    assert_eq!(added.project.dir, demo_project::DIR);
    assert_eq!(projects.list().projects, [added.project]);
    assert_eq!(
        setup.doc()["projects"][0]["addedAt"],
        json!("2001-09-09T01:46:40.000Z")
    );
    projects.remove(&demo_project::key()).unwrap();
    assert_eq!(projects.list().projects, []);
}

#[test]
fn pos_adding_the_same_project_again_returns_it_and_writes_nothing() {
    let setup = Setup::new();
    let projects = setup.over(demo(), None);
    let first = projects.add(demo_project::DIR).unwrap();
    let bytes = setup.config();

    let second = projects.add(demo_project::DIR).unwrap();

    assert!(!second.added);
    assert_eq!(second.project, first.project);
    assert_eq!(setup.config(), bytes);
}

#[test]
fn pos_remove_also_removes_the_project_config() {
    let setup = Setup::new();
    let (other, other_key) = demo_project::sibling("other");
    let key = demo_project::key();
    let doc = json!({"version": 2, "projects": [
        {"key": key, "dir": demo_project::DIR, "name": "demo"},
        {"key": other_key, "dir": other, "name": "other"},
    ], "perProject": {
        key.as_str(): {"maxAgents": 2},
        other_key.as_str(): {"maxAgents": 3},
    }});
    setup.write_config(doc.to_string().as_bytes());
    let projects = setup.over(demo(), None);

    projects.remove(&key).unwrap();

    let written = setup.doc();
    let mut left = Map::new();
    left.insert(other_key.as_str().to_owned(), json!({"maxAgents": 3}));
    assert_eq!(written["perProject"], Value::Object(left));
    assert_eq!(written["projects"].as_array().unwrap().len(), 1);
}

#[test]
fn pos_removing_the_last_project_leaves_no_config_behind() {
    let setup = Setup::new();
    let key = demo_project::key();
    let doc = json!({"version": 2, "projects": [
        {"key": key, "dir": demo_project::DIR, "name": "demo"},
    ], "perProject": {key.as_str(): {"maxAgents": 2}}});
    setup.write_config(doc.to_string().as_bytes());

    setup.over(demo(), None).remove(&key).unwrap();

    let written = setup.doc();
    assert_eq!(written["projects"], json!([]));
    assert_eq!(written["perProject"], json!({}));
}

#[test]
fn neg_add_refuses_a_relative_path_a_missing_folder_and_a_file() {
    let setup = Setup::new();
    let file = beside("file.txt");
    let locked = beside("locked");
    let folders = demo()
        .dir("work/demo-is-never-asked")
        .with(&file, &file, false)
        .failing(&locked, FolderError::Unusable);
    let projects = setup.over(folders, None);

    assert_eq!(
        projects.add("work/demo").unwrap_err(),
        invalid_field("path", "must be an absolute path")
    );
    assert_eq!(
        projects.add(&beside("missing")).unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        projects.add(&file).unwrap_err(),
        invalid_field("path", "must be a folder")
    );
    assert_eq!(
        projects.add(&locked).unwrap_err(),
        invalid_field("path", "cannot be used")
    );
    assert_eq!(setup.config(), None);
}

#[test]
fn neg_add_refuses_a_network_path() {
    let setup = Setup::new();
    let share = beside("share");
    let folders = FakeFolders::default().failing(&share, FolderError::Network);
    let projects = setup.over(folders, None);

    assert_eq!(
        projects.add(&share).unwrap_err(),
        invalid_field("path", "network folders are not supported")
    );
    assert_eq!(setup.config(), None);
}

#[test]
fn neg_add_of_the_101st_project_is_a_limit() {
    let setup = Setup::new();
    setup.listed(100);
    let bytes = setup.config();
    let next = beside("p100");
    let projects = setup.over(FakeFolders::default().dir(&next), None);

    assert_eq!(parts(projects.add(&next).unwrap_err()), limit());
    assert_eq!(setup.config(), bytes);
}

#[test]
fn pos_a_listed_project_is_returned_even_at_the_limit() {
    let setup = Setup::new();
    setup.listed(100);
    let first = beside("p0");
    let projects = setup.over(FakeFolders::default().dir(&first), None);

    let again = projects.add(&first).unwrap();

    assert!(!again.added);
    assert_eq!(again.project.name, "p0");
}

#[test]
fn neg_add_and_remove_over_a_file_nika_cannot_use_are_unavailable() {
    let setup = Setup::new();
    setup.write_config(b"not json");
    let projects = setup.over(demo(), None);

    assert_eq!(
        projects.add(demo_project::DIR).unwrap_err().code,
        ErrorCode::Unavailable
    );
    assert_eq!(
        projects.remove(&demo_project::key()).unwrap_err().code,
        ErrorCode::Unavailable
    );
    assert_eq!(projects.list().projects, []);
    assert_eq!(setup.config(), Some(b"not json".to_vec()));
}

#[test]
fn pos_ten_concurrent_adds_at_99_projects_store_exactly_one() {
    let setup = Setup::new();
    setup.listed(99);
    let dirs: Vec<String> = (0..10).map(|n| beside(&format!("n{n}"))).collect();
    let folders = dirs
        .iter()
        .fold(FakeFolders::default(), |folders, dir| folders.dir(dir));
    let projects = setup.over(folders, None);

    let answers: Vec<Result<Added, ErrorBody>> = thread::scope(|scope| {
        let adds: Vec<_> = dirs
            .iter()
            .map(|dir| scope.spawn(|| projects.add(dir)))
            .collect();
        adds.into_iter().map(|add| add.join().unwrap()).collect()
    });

    let added = answers
        .iter()
        .filter(|answer| answer.as_ref().is_ok_and(|a| a.added))
        .count();
    let refused: Vec<_> = answers
        .into_iter()
        .filter_map(Result::err)
        .map(parts)
        .collect();
    assert_eq!(added, 1);
    assert_eq!(refused, vec![limit(); 9]);
    assert_eq!(projects.list().projects.len(), 100);
}

#[test]
fn pos_ten_concurrent_adds_of_one_folder_store_it_once() {
    let setup = Setup::new();
    let projects = setup.over(demo(), None);

    let added: Vec<bool> = thread::scope(|scope| {
        let adds: Vec<_> = (0..10)
            .map(|_| scope.spawn(|| projects.add(demo_project::DIR)))
            .collect();
        adds.into_iter()
            .map(|add| add.join().unwrap().unwrap().added)
            .collect()
    });

    assert_eq!(added.iter().filter(|added| **added).count(), 1);
    assert_eq!(projects.list().projects.len(), 1);
}

#[test]
fn neg_remove_of_an_unknown_key_is_not_found_and_writes_nothing() {
    let setup = Setup::new();
    let projects = setup.over(demo(), None);
    projects.add(demo_project::DIR).unwrap();
    let bytes = setup.config();

    let unknown = ProjectKey::parse("2222222222222222").unwrap();

    assert_eq!(
        projects.remove(&unknown).unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(setup.config(), bytes);
}

#[test]
fn pos_list_shows_the_home_as_tilde_and_cleans_names() {
    let setup = Setup::new();
    let odd = beside("a\u{7}b");
    let projects = setup.over(FakeFolders::default().dir(&odd), Some(parent()));

    let row = projects.add(&odd).unwrap().project;

    let separator = std::path::MAIN_SEPARATOR;
    assert_eq!(row.name, "a b");
    assert_eq!(row.dir, format!("~{separator}a b"));
    assert_eq!(projects.list().projects, [row]);
}

#[test]
fn neg_a_folder_whose_last_part_cleans_to_nothing_is_named_after_its_path() {
    let setup = Setup::new();
    // The cut of the whole path falls right after a space, which a second reading would take
    // off: the stored name has to read back as it is.
    let start = beside("");
    let long = format!("{start}{} b", "a".repeat(254 - start.len()));
    let dir = Path::new(&long).join("\u{1}").to_str().unwrap().to_owned();
    let projects = setup.over(FakeFolders::default().dir(&dir), None);

    let row = projects.add(&dir).unwrap().project;

    assert_eq!(row.name, long[..254]);
    assert_eq!(projects.list().projects, [row]);
}

#[cfg(unix)]
#[test]
fn pos_add_stores_the_realpath_of_a_link_once() {
    use crate::features::projects::infra::folders::OsFolders;

    let setup = Setup::new();
    let dir = setup.tmp.path().join("demo");
    let link = setup.tmp.path().join("link");
    fs::create_dir(&dir).unwrap();
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let projects = setup.over(OsFolders, None);

    let through_link = projects.add(link.to_str().unwrap()).unwrap();
    let direct = projects.add(dir.to_str().unwrap()).unwrap();

    assert!(through_link.added);
    assert!(!direct.added);
    assert_eq!(through_link.project.name, "demo");
    assert_eq!(projects.list().projects, [through_link.project]);
}

const SID: &str = "11111111-1111-4111-8111-111111111111";

/// A version 2 file that lists the demo project, with `config` as its own config.
fn with_own_config(setup: &Setup, config: &Value) {
    let key = demo_project::key();
    let doc = json!({"version": 2, "projects": [
        {"key": key, "dir": demo_project::DIR, "name": "demo"},
    ], "perProject": {key.as_str(): config}});
    setup.write_config(doc.to_string().as_bytes());
}

fn view(settings: &OwnSettings) -> Value {
    serde_json::to_value(settings).unwrap()
}

fn models(builder: Option<&str>) -> OwnChange {
    let builder = builder.map(|model| ModelId::parse(model).unwrap());
    OwnChange::Models(
        ModelRole::ALL
            .into_iter()
            .map(|role| {
                let model = (role == ModelRole::Builder).then(|| builder.clone());
                (role, model.flatten())
            })
            .collect(),
    )
}

fn unset() -> Value {
    json!({
        "models": {"orchestrator": null, "reasoner": null, "builder": null, "scout": null},
        "permissionMode": null,
        "maxAgents": null,
    })
}

#[test]
fn pos_get_of_a_project_with_no_entry_is_all_null() {
    let setup = Setup::new();
    let projects = setup.over(demo(), None);
    projects.add(demo_project::DIR).unwrap();

    let own = projects.settings(&demo_project::key()).unwrap();

    assert_eq!(view(&own), unset());
}

#[test]
fn pos_set_replace_and_clear_each_field() {
    let setup = Setup::new();
    let projects = setup.over(demo(), None);
    projects.add(demo_project::DIR).unwrap();
    let key = demo_project::key();
    let set = |change| view(&projects.set_settings(&key, change).unwrap());

    assert_eq!(set(OwnChange::MaxAgents(Some(2)))["maxAgents"], json!(2));
    assert_eq!(set(OwnChange::MaxAgents(Some(3)))["maxAgents"], json!(3));
    assert_eq!(set(OwnChange::MaxAgents(None)), unset());
    let plan = OwnChange::PermissionMode(Some(PermissionMode::Plan));
    assert_eq!(set(plan)["permissionMode"], json!("plan"));
    assert_eq!(set(OwnChange::PermissionMode(None)), unset());
    let picked = set(models(Some("sonnet")));
    assert_eq!(picked["models"]["builder"], json!("sonnet"));
    assert_eq!(picked["models"]["scout"], json!(null));
    assert_eq!(set(models(None)), unset());

    assert_eq!(setup.doc()["perProject"], json!({}));
    assert_eq!(view(&projects.settings(&key).unwrap()), unset());
}

#[test]
fn pos_fields_do_not_overwrite_each_other_or_the_pick() {
    let setup = Setup::new();
    let pick = json!({
        "plugins": {"a@b": "on"},
        "skills": {"s1": "off"},
        "orchestratorSessionId": SID,
    });
    with_own_config(&setup, &pick);
    let projects = setup.over(demo(), None);
    let key = demo_project::key();

    projects.set_settings(&key, models(Some("opus"))).unwrap();
    let own = projects
        .set_settings(&key, OwnChange::MaxAgents(Some(4)))
        .unwrap();

    assert_eq!(view(&own)["models"]["builder"], json!("opus"));
    assert_eq!(view(&own)["maxAgents"], json!(4));
    let mut expected = pick;
    expected["models"] = json!({"builder": "opus"});
    expected["maxAgents"] = json!(4);
    assert_eq!(setup.doc()["perProject"][key.as_str()], expected);
}

#[test]
fn neg_a_key_not_listed_is_not_found_and_writes_nothing() {
    let setup = Setup::new();
    let listed = demo_project::key();
    let unlisted = ProjectKey::parse("2222222222222222").unwrap();
    // A hand edit can leave the config of a project that is not listed.
    let doc = json!({"version": 2, "projects": [
        {"key": listed, "dir": demo_project::DIR, "name": "demo"},
    ], "perProject": {unlisted.as_str(): {"maxAgents": 2}}});
    setup.write_config(doc.to_string().as_bytes());
    let projects = setup.over(demo(), None);
    let bytes = setup.config();

    assert_eq!(
        projects.settings(&unlisted).unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        projects
            .set_settings(&unlisted, OwnChange::MaxAgents(Some(3)))
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(setup.config(), bytes);
}

#[test]
fn neg_set_over_a_file_nika_cannot_use_is_unavailable() {
    let setup = Setup::new();
    setup.write_config(b"not json");
    let projects = setup.over(demo(), None);

    assert_eq!(
        projects
            .set_settings(&demo_project::key(), OwnChange::MaxAgents(Some(3)))
            .unwrap_err()
            .code,
        ErrorCode::Unavailable
    );
    assert_eq!(setup.config(), Some(b"not json".to_vec()));
}

#[test]
fn pos_concurrent_one_field_sets_of_one_project_all_land() {
    for round in 0..20 {
        let setup = Setup::new();
        let projects = setup.over(demo(), None);
        projects.add(demo_project::DIR).unwrap();
        let key = demo_project::key();
        let changes = [
            models(Some("haiku")),
            OwnChange::PermissionMode(Some(PermissionMode::Plan)),
            OwnChange::MaxAgents(Some(6)),
        ];

        thread::scope(|scope| {
            for change in changes {
                let (projects, key) = (&projects, &key);
                scope.spawn(move || projects.set_settings(key, change).unwrap());
            }
        });

        let own = view(&projects.settings(&key).unwrap());
        assert_eq!(own["models"]["builder"], json!("haiku"), "{round}");
        assert_eq!(own["permissionMode"], json!("plan"), "{round}");
        assert_eq!(own["maxAgents"], json!(6), "{round}");
    }
}
