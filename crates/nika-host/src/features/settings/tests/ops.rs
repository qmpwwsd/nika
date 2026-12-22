//! Tests of the settings' ops on the wire.

use std::sync::Arc;

use nika_kernel::error::ErrorCode;
use nika_kernel::ops::OpName;
use serde_json::{Value, json};

use crate::features::settings::api::register;
use crate::features::settings::app::SettingsService;
use crate::features::settings::infra::section::SettingsSection;
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::{ConfigDir, run};
use crate::shared::optable::OpTable;

fn table(dir: &ConfigDir) -> OpTable {
    let store = dir.store(vec![Arc::new(SettingsSection)], Arc::new(FakeClock::new()));
    let settings = SettingsService::new(Arc::new(store));
    register(OpTable::new(), &Arc::new(settings))
}

/// The view of the default settings, with `theme` and the two lists.
fn view(theme: &str, warnings: &Value, notices: &Value) -> Value {
    json!({
        "settings": {
            "models": {
                "orchestrator": "claude-fable-5-1", "reasoner": "claude-opus-5-6",
                "builder": "claude-sonnet-5-6", "scout": "claude-haiku-5-5",
            },
            "remoteControl": {"enabled": false, "prefix": ""},
            "permissionMode": "default",
            "limits": {"maxAgents": 5},
            "defaults": {"plugins": {}, "skills": {}},
            "rules": {"localTemplate": null},
            "ui": {"theme": theme, "singleKeyShortcuts": true, "sidebar": "full"},
            "compaction": {"enabled": true, "pct": 80, "window": 400_000},
            "attachments": {"keepDays": 7},
            "terminal": {"engine": "xterm", "theme": "nika"},
        },
        "warnings": warnings,
        "notices": notices,
    })
}

#[test]
fn pos_the_two_ops_answer_in_their_shape() {
    let dir = ConfigDir::new();
    let table = table(&dir);

    assert_eq!(
        run(&table, OpName::SettingsGet, json!({})),
        Ok(view("system", &json!([]), &json!([])))
    );
    assert_eq!(
        run(
            &table,
            OpName::SettingsSet,
            json!({"patch": {"ui": {"theme": "dark"}}})
        ),
        Ok(view("dark", &json!([]), &json!([])))
    );
}

#[test]
fn neg_a_missing_or_stray_argument_is_invalid() {
    let dir = ConfigDir::new();
    let table = table(&dir);
    for (op, args) in [
        (OpName::SettingsGet, json!({"x": 1})),
        (OpName::SettingsGet, json!([])),
        (OpName::SettingsSet, json!({})),
        (OpName::SettingsSet, json!({"patch": 3})),
        (OpName::SettingsSet, json!({"patch": {}, "x": 1})),
    ] {
        assert_eq!(
            run(&table, op, args.clone()),
            Err(ErrorCode::Invalid),
            "{args}"
        );
    }
    assert_eq!(dir.config(), None);
}

#[test]
fn pos_after_a_migration_both_ops_say_what_was_lost() {
    let dir = ConfigDir::new();
    dir.write_config(
        json!({"limits": {"maxAgents": 9}, "fit": {}})
            .to_string()
            .as_bytes(),
    );
    let table = table(&dir);
    let warnings = json!(["limits.maxAgents: must be an integer from 1 to 8; default used"]);
    let notices = json!([
        "Your nika 0.x settings were carried over. Fit and pane placement no longer exist and \
         were removed.",
        "Some nika 0.x settings could not be carried over; the warnings name them. The old file \
         is kept in the migration folder of nika's state folder.",
    ]);
    let expected = view("system", &warnings, &notices);

    // The first `get` is the load that migrates.
    assert_eq!(
        run(&table, OpName::SettingsGet, json!({})),
        Ok(expected.clone())
    );
    assert_eq!(run(&table, OpName::SettingsGet, json!({})), Ok(expected));
    assert_eq!(
        run(
            &table,
            OpName::SettingsSet,
            json!({"patch": {"ui": {"theme": "dark"}}})
        ),
        Ok(view("dark", &warnings, &notices))
    );
}
