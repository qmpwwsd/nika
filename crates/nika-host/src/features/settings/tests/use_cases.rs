//! Tests of the settings' use cases, over a store in a temp folder.

use std::sync::Arc;
use std::thread;

use nika_kernel::error::ErrorCode;
use nika_kernel::ids::BUILTIN_KINDS;
use serde_json::{Map, Value, json};

use super::lists_of;
use crate::features::settings::app::{SettingsService, modes_answer};
use crate::features::settings::domain::schema::Compaction;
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
fn pos_compaction_is_what_the_settings_hold() {
    let dir = ConfigDir::new();
    let service = service(&dir);
    service
        .set(&patch(
            &json!({"compaction": {"enabled": false, "pct": 40}}),
        ))
        .unwrap();
    let held = service.compaction();
    assert_eq!((held.enabled, held.pct), (false, 40));
}

#[test]
fn neg_compaction_without_a_file_is_the_default() {
    assert_eq!(
        service(&ConfigDir::new()).compaction(),
        Compaction::default()
    );
}

#[test]
fn pos_modes_are_the_six_in_order_without_bypass() {
    assert_eq!(
        modes_answer(),
        json!({"modes": ["default", "manual", "acceptEdits", "plan", "auto", "dontAsk"]})
    );
}

const UNUSABLE_KINDS: &str = "kinds.json could not be used; only the built-in kinds are listed \
                              and nothing is saved until you fix or remove the file";

/// The answer of `kinds.list`.
fn kinds_listed(dir: &ConfigDir) -> Value {
    serde_json::to_value(lists_of(dir).kinds()).unwrap()
}

fn save_kinds(dir: &ConfigDir, args: &Value) -> Result<(), ErrorCode> {
    lists_of(dir)
        .save_kinds(args)
        .map(drop)
        .map_err(|error| error.code)
}

fn one_kind() -> Value {
    json!({"kinds": [{"name": "a1", "label": "A1", "icon": "bot", "role": "builder"}]})
}

#[test]
fn pos_list_gives_the_seven_builtins_first() {
    let dir = ConfigDir::new();

    let answer = kinds_listed(&dir);

    assert_eq!(answer["kinds"].as_array().unwrap().len(), 7);
    assert_eq!(answer["warnings"], json!([]));
    assert_eq!(
        answer["kinds"][0],
        json!({"name": "coder", "label": "Coder", "icon": "terminal", "role": "builder",
               "builtin": true})
    );
    for (i, name) in BUILTIN_KINDS.iter().enumerate() {
        assert_eq!(answer["kinds"][i]["name"], json!(name));
    }
}

#[test]
fn pos_save_then_list_returns_the_user_kinds_after_the_builtins() {
    let dir = ConfigDir::new();
    let args = json!({"kinds": [{"name": "data-analyst", "label": "Data analyst",
                                 "icon": "activity", "role": "reasoner"}]});

    save_kinds(&dir, &args).unwrap();

    let kinds = kinds_listed(&dir)["kinds"].clone();
    assert_eq!(kinds.as_array().unwrap().len(), 8);
    assert_eq!(
        kinds[7],
        json!({"name": "data-analyst", "label": "Data analyst", "icon": "activity",
               "role": "reasoner", "builtin": false})
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = std::fs::metadata(dir.paths.kinds_file()).unwrap();
        assert_eq!(file.permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn neg_kinds_json_garbage_lists_the_builtins_with_a_warning() {
    for text in [
        "",
        "[]",
        "{",
        "{\"kinds\": []}",
        "{\"version\": \"1\", \"kinds\": []}",
        "{\"version\": 2, \"kinds\": []}",
        "{\"version\": 1}",
        "{\"version\": 1, \"kinds\": 3}",
    ] {
        let dir = ConfigDir::new();
        std::fs::write(dir.paths.kinds_file(), text).unwrap();

        let answer = kinds_listed(&dir);

        assert_eq!(answer["warnings"], json!([UNUSABLE_KINDS]), "{text}");
        assert_eq!(answer["kinds"].as_array().unwrap().len(), 7, "{text}");
        assert_eq!(
            save_kinds(&dir, &one_kind()),
            Err(ErrorCode::Unavailable),
            "{text}"
        );
        let after = std::fs::read_to_string(dir.paths.kinds_file()).unwrap();
        assert_eq!(after, text);
    }
}

/// Writes a version 1 `kinds.json` that holds `entries` as they are.
fn write_kinds(dir: &ConfigDir, entries: &[Value]) {
    let text = json!({"version": 1, "kinds": entries}).to_string();
    std::fs::write(dir.paths.kinds_file(), text).unwrap();
}

fn good_entry(name: &str) -> Value {
    json!({"name": name, "label": name, "icon": "bot", "role": "builder"})
}

/// The names of the listed kinds, in their order.
fn listed_names(answer: &Value) -> Vec<&str> {
    let kinds = answer["kinds"].as_array().unwrap();
    kinds.iter().map(|k| k["name"].as_str().unwrap()).collect()
}

#[test]
fn neg_more_than_32_in_the_file_lists_the_first_32_and_says_so() {
    let dir = ConfigDir::new();
    let names: Vec<String> = (0..33).map(|n| format!("u{n:02}")).collect();
    let entries: Vec<Value> = names.iter().map(|name| good_entry(name)).collect();
    write_kinds(&dir, &entries);

    let answer = kinds_listed(&dir);

    let mut expected: Vec<&str> = BUILTIN_KINDS.to_vec();
    expected.extend(names.iter().take(32).map(String::as_str));
    assert_eq!(listed_names(&answer), expected);
    assert_eq!(
        answer["warnings"],
        json!(["kinds: more than 32 entries; the first 32 are kept"])
    );
}

#[test]
fn neg_a_bad_entry_in_the_file_is_dropped_and_named() {
    let dir = ConfigDir::new();
    let mut bad = good_entry("bad-one");
    bad["role"] = json!("boss");
    write_kinds(&dir, &[good_entry("u00"), bad, good_entry("u02")]);

    let answer = kinds_listed(&dir);

    let mut expected: Vec<&str> = BUILTIN_KINDS.to_vec();
    expected.extend(["u00", "u02"]);
    assert_eq!(listed_names(&answer), expected);
    assert_eq!(answer["warnings"], json!(["kinds entry 1 dropped"]));
}

/// The built-ins are listed with the warning, and a save is refused.
fn assert_kinds_file_unusable(dir: &ConfigDir) {
    let answer = kinds_listed(dir);
    assert_eq!(answer["warnings"], json!([UNUSABLE_KINDS]));
    assert_eq!(answer["kinds"].as_array().unwrap().len(), 7);
    assert_eq!(save_kinds(dir, &one_kind()), Err(ErrorCode::Unavailable));
}

#[test]
fn neg_an_oversize_or_linked_kinds_file_is_not_read_and_save_is_unavailable() {
    let oversize = ConfigDir::new();
    let mut text = json!({"version": 1, "kinds": []}).to_string();
    text.push_str(&" ".repeat(65_537 - text.len()));
    std::fs::write(oversize.paths.kinds_file(), &text).unwrap();

    assert_kinds_file_unusable(&oversize);

    let after = std::fs::read_to_string(oversize.paths.kinds_file()).unwrap();
    assert_eq!(after, text);

    #[cfg(unix)]
    {
        let linked = ConfigDir::new();
        let real = linked.tmp.path().join("elsewhere.json");
        let text = json!({"version": 1, "kinds": one_kind()["kinds"]}).to_string();
        std::fs::write(&real, &text).unwrap();
        std::os::unix::fs::symlink(&real, linked.paths.kinds_file()).unwrap();

        assert_kinds_file_unusable(&linked);

        assert_eq!(std::fs::read_to_string(&real).unwrap(), text);
        let link = std::fs::symlink_metadata(linked.paths.kinds_file()).unwrap();
        assert!(link.file_type().is_symlink());
    }
}

#[test]
fn neg_save_refuses_the_same_values_and_writes_nothing() {
    let dir = ConfigDir::new();
    let good = one_kind()["kinds"][0].clone();
    let with = |field: &str, value: &str| {
        let mut entry = good.clone();
        entry[field] = json!(value);
        entry
    };

    for (entry, field) in [
        (with("name", "coder"), "name"),
        (with("name", "Bad"), "name"),
        (with("icon", "sparkle"), "icon"),
        (with("role", "boss"), "role"),
        (with("label", "\u{1b}[31m"), "label"),
        (with("label", "a\u{200b}b"), "label"),
        (with("x", "1"), "keys"),
        (json!(3), "keys"),
    ] {
        let error = lists_of(&dir)
            .save_kinds(&json!({"kinds": [entry]}))
            .unwrap_err();

        assert_eq!(error.code, ErrorCode::Invalid, "{entry}");
        assert_eq!(
            error.detail,
            Some(json!({"index": 0, "field": field})),
            "{entry}"
        );
    }
    let too_many: Vec<Value> = (0..33).map(|n| with("name", &format!("u{n}"))).collect();
    let error = lists_of(&dir)
        .save_kinds(&json!({"kinds": too_many}))
        .unwrap_err();
    assert_eq!(error, invalid_field("kinds", "at most 32"));

    assert!(!dir.paths.kinds_file().exists());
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
        json!({
            "theme": "dark", "singleKeyShortcuts": true, "sidebar": "rail",
            "pageWidth": "compact", "density": "comfortable", "sessionView": "split",
        })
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
