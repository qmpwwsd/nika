//! Tests of the settings that only the app uses: the page's width, rows and session view, what
//! happens after a restart and the two notifications. Also what a saved bypass mode reads as.

use std::sync::Arc;

use nika_kernel::ops::OpName;
use serde_json::{Map, Value, json};

use crate::features::settings::api::register;
use crate::features::settings::app::SettingsService;
use crate::features::settings::infra::section::SettingsSection;
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::{ConfigDir, run};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::invalid_field;

fn service(dir: &ConfigDir) -> Arc<SettingsService> {
    let store = dir.store(vec![Arc::new(SettingsSection)], Arc::new(FakeClock::new()));
    Arc::new(SettingsService::new(Arc::new(store)))
}

/// The answer of `settings.get` by a host that just started on `dir`.
fn get(dir: &ConfigDir) -> Value {
    let table = register(OpTable::new(), &service(dir));
    run(&table, OpName::SettingsGet, json!({})).unwrap()
}

fn patch(value: &Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

/// A version 2 file that holds `key` of `group`.
fn file_with(group: &str, key: &str, value: &Value) -> ConfigDir {
    let dir = ConfigDir::new();
    let mut doc = json!({"version": 2});
    doc[group] = json!({ key: value });
    dir.write_config(doc.to_string().as_bytes());
    dir
}

/// One setting: group, key, the default, the other values, a wrong one and why.
type Row = (
    &'static str,
    &'static str,
    Value,
    Vec<Value>,
    Value,
    &'static str,
);

/// The six settings of the app.
fn table() -> [Row; 6] {
    let choice = |name: &str| json!(name);
    let toggle = "must be true or false";
    [
        (
            "ui",
            "pageWidth",
            choice("compact"),
            vec![choice("full")],
            choice("wide"),
            "must be full or compact",
        ),
        (
            "ui",
            "density",
            choice("comfortable"),
            vec![choice("compact")],
            choice("dense"),
            "must be comfortable or compact",
        ),
        (
            "ui",
            "sessionView",
            choice("split"),
            vec![choice("chat"), choice("terminal")],
            choice("tabs"),
            "must be chat, split or terminal",
        ),
        (
            "host",
            "afterRestart",
            choice("ask"),
            vec![choice("resume"), choice("nothing")],
            choice("maybe"),
            "must be ask, resume or nothing",
        ),
        (
            "notifications",
            "needsYou",
            json!(true),
            vec![json!(false)],
            json!("off"),
            toggle,
        ),
        (
            "notifications",
            "workflowFailed",
            json!(true),
            vec![json!(false)],
            json!(0),
            toggle,
        ),
    ]
}

#[test]
fn pos_a_file_without_the_new_keys_has_their_defaults_and_no_warning() {
    let dir = file_with("ui", "theme", &json!("dark"));

    let answer = get(&dir);

    for (group, key, default, ..) in table() {
        assert_eq!(answer["settings"][group][key], default, "{group}.{key}");
    }
    assert_eq!(answer["settings"]["ui"]["theme"], json!("dark"));
    assert_eq!(answer["warnings"], json!([]));
}

#[test]
fn pos_each_value_of_the_table_is_saved_and_read_back() {
    for (group, key, default, others, ..) in table() {
        for value in others.into_iter().chain([default]) {
            let dir = ConfigDir::new();
            let change = patch(&json!({group: {key: value}}));

            service(&dir).set(&change).unwrap();

            assert_eq!(
                get(&dir)["settings"][group][key],
                value,
                "{group}.{key} {value}"
            );
        }
    }
}

#[test]
fn neg_a_wrong_value_in_the_file_is_the_default_with_one_warning() {
    for (group, key, default, _, wrong, why) in table() {
        let answer = get(&file_with(group, key, &wrong));

        assert_eq!(answer["settings"][group][key], default, "{group}.{key}");
        assert_eq!(
            answer["warnings"],
            json!([format!("{group}.{key}: {why}; default used")])
        );
    }
}

#[test]
fn neg_a_wrong_value_in_a_patch_names_its_field() {
    for (group, key, _, _, wrong, why) in table() {
        let dir = ConfigDir::new();
        let change = patch(&json!({group: {key: wrong}}));

        let refused = service(&dir).set(&change).err();

        let field = format!("{group}.{key}");
        assert_eq!(refused, Some(invalid_field(&field, why)), "{field}");
        assert_eq!(dir.config(), None, "{field}");
    }
}

#[test]
fn pos_the_other_keys_of_a_group_stay() {
    let dir = ConfigDir::new();
    let service = service(&dir);
    service
        .set(&patch(&json!({"ui": {"theme": "dark"}})))
        .unwrap();

    service
        .set(&patch(&json!({"ui": {"density": "compact"}})))
        .unwrap();

    let ui = get(&dir)["settings"]["ui"].clone();
    assert_eq!(
        (&ui["theme"], &ui["density"]),
        (&json!("dark"), &json!("compact"))
    );
}

/// The page has words for the six modes of the kernel only, so no other may reach it.
#[test]
fn neg_a_bypass_mode_in_the_file_never_reaches_the_page() {
    let dir = ConfigDir::new();
    dir.write_config(
        json!({"version": 2, "permissionMode": "bypassPermissions"})
            .to_string()
            .as_bytes(),
    );

    let answer = get(&dir);

    assert_eq!(answer["settings"]["permissionMode"], json!("default"));
    assert_eq!(
        answer["warnings"],
        json!(["permissionMode: bypassPermissions is never allowed; default used"])
    );
}
