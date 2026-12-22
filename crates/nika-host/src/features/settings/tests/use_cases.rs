//! Tests of the settings' use cases, over a store in a temp folder.

use std::sync::Arc;
use std::thread;

use nika_kernel::error::ErrorCode;
use serde_json::{Map, Value, json};

use crate::features::settings::app::SettingsService;
use crate::features::settings::infra::section::SettingsSection;
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::ConfigDir;
use crate::shared::pipeline::invalid_field;

fn service(dir: &ConfigDir) -> SettingsService {
    let store = dir.store(vec![Arc::new(SettingsSection)], Arc::new(FakeClock::new()));
    SettingsService::new(Arc::new(store))
}

fn patch(value: &Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn pos_a_partial_patch_merges_one_level_deep_and_is_saved() {
    let dir = ConfigDir::new();
    let settings = service(&dir);

    settings
        .set(&patch(&json!({"ui": {"sidebar": "rail"}})))
        .unwrap();
    settings
        .set(&patch(&json!({"ui": {"theme": "dark"}})))
        .unwrap();

    assert_eq!(
        dir.doc()["ui"],
        json!({"theme": "dark", "singleKeyShortcuts": true, "sidebar": "rail"})
    );
}

#[test]
fn pos_each_group_round_trips() {
    let dir = ConfigDir::new();
    let settings = service(&dir);
    let groups = json!({
        "models": {
            "orchestrator": "claude-fable-5-1", "reasoner": "claude-opus-5-6",
            "builder": "claude-sonnet-5-6", "scout": "haiku",
        },
        "remoteControl": {"enabled": true, "prefix": "demo"},
        "permissionMode": "acceptEdits",
        "limits": {"maxAgents": 8},
        "rules": {"localTemplate": "my_rules-2.md"},
        "compaction": {"enabled": true, "pct": 95, "window": "model"},
        "attachments": {"keepDays": 30},
        "terminal": {"engine": "ghostty", "theme": "tokyo-night-moon"},
    });

    for (key, value) in groups.as_object().unwrap() {
        let mut one = Map::new();
        one.insert(key.clone(), value.clone());
        settings.set(&one).unwrap();
    }

    let view = serde_json::to_value(settings.get()).unwrap();
    for (key, value) in groups.as_object().unwrap() {
        assert_eq!(&view["settings"][key], value, "{key}");
        assert_eq!(&dir.doc()[key], value, "{key}");
    }
}

#[test]
fn pos_set_answers_the_view_that_get_then_gives() {
    let dir = ConfigDir::new();
    let settings = service(&dir);

    let answered = settings
        .set(&patch(&json!({"limits": {"maxAgents": 2}})))
        .unwrap();

    assert_eq!(answered, settings.get());
}

#[test]
fn neg_a_refused_patch_writes_nothing() {
    let dir = ConfigDir::new();
    let settings = service(&dir);
    settings
        .set(&patch(&json!({"limits": {"maxAgents": 2}})))
        .unwrap();
    let bytes = dir.config();

    for (bad, field, why) in [
        (
            json!({"perProject": {}}),
            "patch",
            "unknown or read-only key",
        ),
        (
            json!({"limits": {"maxAgents": 3}, "ui": {"theme": "blue"}}),
            "ui.theme",
            "must be system, light or dark",
        ),
    ] {
        assert_eq!(
            settings.set(&patch(&bad)).unwrap_err(),
            invalid_field(field, why),
            "{bad}"
        );
    }

    assert_eq!(dir.config(), bytes);
}

#[test]
fn pos_get_carries_the_load_warnings_of_the_file() {
    let dir = ConfigDir::new();
    dir.write_config(
        json!({"version": 2, "ui": {"theme": "blue"}})
            .to_string()
            .as_bytes(),
    );

    let view = serde_json::to_value(service(&dir).get()).unwrap();

    assert_eq!(
        view["warnings"],
        json!(["ui.theme: must be system, light or dark; default used"])
    );
    assert_eq!(view["notices"], json!([]));
    assert_eq!(view["settings"]["ui"]["theme"], json!("system"));
}

#[test]
fn neg_set_on_a_file_nika_cannot_use_is_unavailable() {
    let dir = ConfigDir::new();
    dir.write_config(b"not json");

    let error = service(&dir)
        .set(&patch(&json!({"ui": {"theme": "dark"}})))
        .unwrap_err();

    assert_eq!(error.code, ErrorCode::Unavailable);
    assert_eq!(dir.config(), Some(b"not json".to_vec()));
}

#[cfg(unix)]
#[test]
fn neg_set_on_a_linked_file_is_unavailable() {
    let dir = ConfigDir::new();
    let real = dir.tmp.path().join("elsewhere.json");
    std::fs::write(&real, r#"{"version":2}"#).unwrap();
    std::os::unix::fs::symlink(&real, dir.paths.config_file()).unwrap();

    let error = service(&dir)
        .set(&patch(&json!({"ui": {"theme": "dark"}})))
        .unwrap_err();

    assert_eq!(error.code, ErrorCode::Unavailable);
    assert_eq!(std::fs::read_to_string(&real).unwrap(), r#"{"version":2}"#);
}

#[test]
fn pos_two_clients_that_change_two_groups_at_once_both_land() {
    for _ in 0..20 {
        let dir = ConfigDir::new();
        let settings = service(&dir);
        let changes = [
            patch(&json!({"ui": {"theme": "dark"}})),
            patch(&json!({"limits": {"maxAgents": 3}})),
        ];

        thread::scope(|scope| {
            for change in &changes {
                let settings = &settings;
                scope.spawn(move || settings.set(change).unwrap());
            }
        });

        let doc = dir.doc();
        assert_eq!(doc["ui"]["theme"], json!("dark"));
        assert_eq!(doc["limits"]["maxAgents"], json!(3));
    }
}
