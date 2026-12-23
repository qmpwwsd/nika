//! Tests of the project list's ops on the wire.

use std::sync::Arc;

use nika_kernel::error::ErrorCode;
use nika_kernel::ops::OpName;
use serde_json::{Value, json};

use crate::features::projects::api::register;
use crate::features::projects::app::Projects;
use crate::features::projects::infra::folders::OsFolders;
use crate::features::projects::infra::section::ProjectsSection;
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::{ConfigDir, run};
use crate::shared::optable::OpTable;

/// The ops over a store in the folders of `dir`.
fn table(dir: &ConfigDir) -> OpTable {
    let clock = Arc::new(FakeClock::new());
    let store = dir.store(vec![Arc::new(ProjectsSection)], clock.clone());
    let projects = Projects::new(Arc::new(store), Arc::new(OsFolders), clock, None);
    register(OpTable::new(), &Arc::new(projects))
}

#[test]
fn pos_the_three_ops_answer_in_their_shapes() {
    let config = ConfigDir::new();
    let table = table(&config);
    let dir = config.tmp.path().join("demo");
    std::fs::create_dir(&dir).unwrap();

    let added = run(&table, OpName::ProjectsAdd, json!({"path": dir})).unwrap();

    let key = added["project"]["key"].clone();
    let project = added["project"].clone();
    assert_eq!(added, json!({"project": project, "added": true}));
    assert_eq!(project["name"], json!("demo"));
    assert!(project["dir"].is_string());
    assert_eq!(
        run(&table, OpName::ProjectsList, json!({})),
        Ok(json!({"projects": [project], "warnings": [], "notices": []}))
    );
    assert_eq!(
        run(&table, OpName::ProjectsRemove, json!({"key": key})),
        Ok(json!({}))
    );
    assert_eq!(
        run(&table, OpName::ProjectsList, json!({})),
        Ok(json!({"projects": [], "warnings": [], "notices": []}))
    );
}

#[test]
fn neg_list_over_a_garbage_file_gives_no_project_and_the_warning() {
    let config = ConfigDir::new();
    config.write_config(b"{\"projects\": [");
    let table = table(&config);

    assert_eq!(
        run(&table, OpName::ProjectsList, json!({})),
        Ok(json!({
            "projects": [],
            "warnings": [
                "config.json is not a JSON object; defaults are used and nothing is saved until \
                 you fix or remove the file",
            ],
            "notices": [],
        }))
    );
}

#[test]
fn pos_list_after_a_lossy_migration_gives_its_warnings_and_notices() {
    let config = ConfigDir::new();
    config.write_config(
        json!({
            "projects": 3,
            "perProject": {"1111111111111111": {"panePlacement": "beside"}},
        })
        .to_string()
        .as_bytes(),
    );
    let table = table(&config);
    let expected = json!({
        "projects": [],
        "warnings": ["projects: must be a list; dropped"],
        "notices": [
            "Your nika 0.x settings were carried over. Fit and pane placement no longer exist \
             and were removed.",
            "Some nika 0.x settings could not be carried over; the warnings name them. The old \
             file is kept in the migration folder of nika's state folder.",
        ],
    });

    // The first `list` is the load that migrates.
    assert_eq!(
        run(&table, OpName::ProjectsList, json!({})),
        Ok(expected.clone())
    );
    assert_eq!(run(&table, OpName::ProjectsList, json!({})), Ok(expected));
}

#[test]
fn neg_add_args_other_than_one_path_are_invalid() {
    let config = ConfigDir::new();
    let table = table(&config);
    for args in [
        json!({}),
        json!({"path": 3}),
        json!({"path": "/w", "x": 1}),
        json!({"path": "a".repeat(4097)}),
        json!([]),
    ] {
        assert_eq!(
            run(&table, OpName::ProjectsAdd, args.clone()),
            Err(ErrorCode::Invalid),
            "{args}"
        );
    }
}

#[test]
fn pos_a_path_of_4096_bytes_passes_the_check() {
    let config = ConfigDir::new();
    let table = table(&config);
    let entry = table.get(OpName::ProjectsAdd).unwrap();

    assert_eq!((entry.check)(&json!({"path": "a".repeat(4096)})), Ok(()));
}

#[test]
fn pos_the_two_settings_ops_answer_in_their_shape() {
    let config = ConfigDir::new();
    let table = table(&config);
    let dir = config.tmp.path().join("demo");
    std::fs::create_dir(&dir).unwrap();
    let added = run(&table, OpName::ProjectsAdd, json!({"path": dir})).unwrap();
    let key = added["project"]["key"].clone();
    let own = |builder: Value, max_agents: Value| {
        json!({
            "models": {
                "orchestrator": null, "reasoner": null, "builder": builder, "scout": null,
            },
            "permissionMode": null,
            "maxAgents": max_agents,
        })
    };

    assert_eq!(
        run(&table, OpName::ProjectsSettingsGet, json!({"key": key})),
        Ok(own(json!(null), json!(null)))
    );
    assert_eq!(
        run(
            &table,
            OpName::ProjectsSettingsSet,
            json!({"key": key, "maxAgents": 2})
        ),
        Ok(own(json!(null), json!(2)))
    );
    assert_eq!(
        run(&table, OpName::ProjectsSettingsGet, json!({"key": key})),
        Ok(own(json!(null), json!(2)))
    );
}

#[test]
fn neg_projects_settings_set_refuses_bypass_and_the_file_stays() {
    let config = ConfigDir::new();
    let table = table(&config);
    let dir = config.tmp.path().join("demo");
    std::fs::create_dir(&dir).unwrap();
    let added = run(&table, OpName::ProjectsAdd, json!({"path": dir})).unwrap();
    let key = added["project"]["key"].clone();
    let saved = config.config().unwrap();

    let bypass = json!({"key": key, "permissionMode": "bypassPermissions"});

    assert_eq!(
        run(&table, OpName::ProjectsSettingsSet, bypass),
        Err(ErrorCode::Invalid)
    );
    assert_eq!(config.config(), Some(saved));
}

#[test]
fn neg_the_settings_ops_refuse_a_missing_or_stray_argument() {
    let config = ConfigDir::new();
    let table = table(&config);
    for (op, args) in [
        (OpName::ProjectsSettingsGet, json!({})),
        (OpName::ProjectsSettingsGet, json!({"key": "short"})),
        (
            OpName::ProjectsSettingsGet,
            json!({"key": "1111111111111111", "x": 1}),
        ),
        (
            OpName::ProjectsSettingsSet,
            json!({"key": "1111111111111111"}),
        ),
        (
            OpName::ProjectsSettingsSet,
            json!({"key": "1111111111111111", "maxAgents": 2, "x": 1}),
        ),
    ] {
        assert_eq!(
            run(&table, op, args.clone()),
            Err(ErrorCode::Invalid),
            "{args}"
        );
    }
}

#[test]
fn neg_list_and_remove_refuse_other_args() {
    let config = ConfigDir::new();
    let table = table(&config);
    for (op, args) in [
        (OpName::ProjectsList, json!({"x": 1})),
        (OpName::ProjectsList, json!(null)),
        (OpName::ProjectsRemove, json!({})),
        (OpName::ProjectsRemove, json!({"key": "short"})),
        (
            OpName::ProjectsRemove,
            json!({"key": "1111111111111111", "x": 1}),
        ),
    ] {
        assert_eq!(
            run(&table, op, args.clone()),
            Err(ErrorCode::Invalid),
            "{args}"
        );
    }
}
