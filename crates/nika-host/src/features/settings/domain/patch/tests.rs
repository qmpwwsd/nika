use nika_kernel::error::ErrorBody;
use serde_json::{Map, Value, json};

use super::*;
use crate::features::settings::domain::schema::settings_from;
use crate::shared::pipeline::invalid_field;

fn object(value: &Value) -> &Map<String, Value> {
    value.as_object().unwrap()
}

/// Settings with something set in every group that a patch merges into.
fn current() -> Settings {
    let doc = json!({
        "remoteControl": {"enabled": true, "prefix": "demo"},
        "permissionMode": "plan",
        "defaults": {"plugins": {"a@b": "on"}},
        "rules": {"localTemplate": "base.md"},
        "ui": {"theme": "light", "sidebar": "rail"},
    });
    let mut warnings = Vec::new();
    let settings = settings_from(object(&doc), &mut warnings);
    assert_eq!(warnings, Vec::<String>::new());
    settings
}

fn patched(patch: &Value) -> Value {
    let settings = apply_patch(&current(), object(patch)).unwrap();
    Value::Object(settings_to(&settings))
}

fn refused(patch: &Value) -> ErrorBody {
    apply_patch(&current(), object(patch)).unwrap_err()
}

#[test]
fn pos_a_group_merges_one_level_deep_and_a_value_replaces() {
    let got = patched(&json!({"ui": {"theme": "dark"}, "permissionMode": "auto"}));

    assert_eq!(
        got["ui"],
        json!({
            "theme": "dark", "singleKeyShortcuts": true, "sidebar": "rail",
            "pageWidth": "compact", "density": "comfortable", "sessionView": "split",
        })
    );
    assert_eq!(got["permissionMode"], json!("auto"));
    assert_eq!(got["defaults"]["plugins"], json!({"a@b": "on"}));
}

#[test]
fn pos_null_is_a_value_and_an_empty_patch_changes_nothing() {
    let got = patched(&json!({"rules": {"localTemplate": null}, "remoteControl": {"prefix": ""}}));
    assert_eq!(got["rules"], json!({"localTemplate": null}));
    assert_eq!(got["remoteControl"], json!({"enabled": true, "prefix": ""}));

    assert_eq!(apply_patch(&current(), &Map::new()), Ok(current()));
}

#[test]
fn neg_read_only_and_unknown_keys_are_refused() {
    for key in [
        "projects",
        "perProject",
        "defaults",
        "version",
        "fit",
        "panePlacement",
        "__proto__",
        "zz",
    ] {
        let mut patch = Map::new();
        patch.insert(key.to_owned(), json!({}));
        assert_eq!(
            apply_patch(&current(), &patch).unwrap_err(),
            invalid_field("patch", "unknown or read-only key"),
            "{key}"
        );
    }
}

#[test]
fn neg_bad_values_are_refused_naming_the_field_and_why() {
    for (patch, field, why) in [
        (
            json!({"permissionMode": "bypassPermissions"}),
            "permissionMode",
            "bypassPermissions is never allowed",
        ),
        (
            json!({"permissionMode": {"a": 1}}),
            "permissionMode",
            "must be default, manual, acceptEdits, plan, auto or dontAsk",
        ),
        (
            json!({"ui": {"theme": "blue"}}),
            "ui.theme",
            "must be system, light or dark",
        ),
        (
            json!({"ui": {"singleKeyShortcuts": 1}}),
            "ui.singleKeyShortcuts",
            "must be true or false",
        ),
        (
            json!({"ui": {"sidebar": "x"}}),
            "ui.sidebar",
            "must be full or rail",
        ),
        (json!({"ui": {"zz": 1}}), "ui", "unknown key"),
        (json!({"ui": 3}), "ui", "must be an object"),
        (json!({"models": null}), "models", "must be an object"),
    ] {
        assert_eq!(refused(&patch), invalid_field(field, why), "{patch}");
    }
}

#[test]
fn neg_values_out_of_range_or_shape_are_refused_naming_the_field_and_why() {
    for (patch, field, why) in [
        (
            json!({"compaction": {"pct": 96}}),
            "compaction.pct",
            "must be an integer from 20 to 95",
        ),
        (
            json!({"compaction": {"window": 300_000}}),
            "compaction.window",
            "must be 200000, 400000, 1000000 or \"model\"",
        ),
        (
            json!({"attachments": {"keepDays": 0}}),
            "attachments.keepDays",
            "must be an integer from 1 to 30",
        ),
        (
            json!({"limits": {"maxAgents": 9}}),
            "limits.maxAgents",
            "must be an integer from 1 to 8",
        ),
        (
            json!({"terminal": {"theme": "dracula"}}),
            "terminal.theme",
            "unknown theme",
        ),
        (
            json!({"models": {"builder": "gpt 4"}}),
            "models.builder",
            "must be a Claude model id or alias",
        ),
        (
            json!({"remoteControl": {"prefix": "-x"}}),
            "remoteControl.prefix",
            "must be empty or a prefix of a-z, 0-9 and -",
        ),
    ] {
        assert_eq!(refused(&patch), invalid_field(field, why), "{patch}");
    }
}

#[test]
fn neg_a_refusal_holds_no_text_of_the_request() {
    let secret = "zz-request-text";
    for patch in [
        json!({secret: 1}),
        json!({"ui": {secret: 1}}),
        json!({"ui": {"theme": secret}}),
    ] {
        let error = format!("{:?}", refused(&patch));
        assert!(!error.contains(secret), "{error}");
    }
}

#[test]
fn neg_the_first_refusal_is_a_top_level_key_then_the_first_field_of_the_key_order() {
    let patch = json!({"ui": {"theme": "x"}, "zz": 1});
    assert_eq!(
        refused(&patch),
        invalid_field("patch", "unknown or read-only key")
    );

    // `models` is before `ui` in the order of the keys, though after it in the patch's text.
    let patch = json!({"ui": {"theme": "x"}, "models": {"scout": 1}});
    assert_eq!(
        refused(&patch),
        invalid_field("models.scout", "must be a Claude model id or alias")
    );
}
