//! Tests of the settings' ops on the wire.

use std::sync::Arc;

use nika_kernel::error::ErrorCode;
use nika_kernel::ops::OpName;
use nika_platform::user::current_owner;
use serde_json::{Value, json};

use super::lists_of;
use crate::features::settings::api::{register, register_lists};
use crate::features::settings::app::SettingsService;
use crate::features::settings::infra::section::SettingsSection;
use crate::features::settings::{KindsFile, OsTemplates, lists};
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::{ConfigDir, run};
use crate::shared::log::{HostLog, write_failures};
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
            "ui": {
                "theme": theme, "singleKeyShortcuts": true, "sidebar": "full",
                "pageWidth": "compact", "density": "comfortable", "sessionView": "split",
            },
            "compaction": {"enabled": true, "pct": 80, "window": 400_000},
            "attachments": {"keepDays": 7},
            "terminal": {"engine": "xterm", "theme": "nika"},
            "host": {"afterRestart": "ask"},
            "notifications": {"needsYou": true, "workflowFailed": true},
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
fn neg_settings_set_refuses_bypass_and_the_file_stays() {
    let dir = ConfigDir::new();
    let table = table(&dir);
    let theme = json!({"patch": {"ui": {"theme": "dark"}}});
    run(&table, OpName::SettingsSet, theme).unwrap();
    let saved = dir.config().unwrap();

    let bypass = json!({"patch": {"permissionMode": "bypassPermissions"}});

    assert_eq!(
        run(&table, OpName::SettingsSet, bypass),
        Err(ErrorCode::Invalid)
    );
    assert_eq!(dir.config(), Some(saved));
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

#[test]
fn pos_notices_seen_answers_empty_and_ends_them_for_the_next_host() {
    let dir = ConfigDir::new();
    dir.write_config(json!({"fit": {}}).to_string().as_bytes());
    let first = table(&dir);
    run(&first, OpName::SettingsGet, json!({})).unwrap();
    let next = table(&dir);
    let told = run(&next, OpName::SettingsGet, json!({})).unwrap();
    assert_eq!(told["notices"].as_array().map(Vec::len), Some(1));

    for _ in 0..2 {
        assert_eq!(run(&next, OpName::NoticesSeen, json!({})), Ok(json!({})));
    }

    let seen = run(&table(&dir), OpName::SettingsGet, json!({})).unwrap();
    assert_eq!(seen["notices"], json!([]));
    assert_eq!(seen["warnings"], json!([]));
}

#[test]
fn neg_notices_seen_takes_no_argument() {
    let dir = ConfigDir::new();
    let table = table(&dir);
    for args in [json!({"x": 1}), json!([])] {
        assert_eq!(
            run(&table, OpName::NoticesSeen, args.clone()),
            Err(ErrorCode::Invalid),
            "{args}"
        );
    }
}

#[test]
fn pos_a_failed_kinds_write_is_one_log_line() {
    let dir = ConfigDir::new();
    let log = Arc::new(HostLog::open(&dir.paths).unwrap());
    let owner = current_owner().unwrap();
    let templates = OsTemplates::new(dir.paths.templates_dir(), owner.clone());
    let kinds = KindsFile::new(&dir.paths, owner, write_failures(log));
    let table = register_lists(OpTable::new(), &lists(templates, kinds));
    // With no config folder the file is missing, and its write fails.
    std::fs::remove_dir(&dir.paths.config).unwrap();

    assert_eq!(
        run(&table, OpName::KindsSave, json!({"kinds": []})),
        Err(ErrorCode::Unavailable)
    );
    // A request that is refused writes no line.
    assert_eq!(
        run(&table, OpName::KindsSave, json!({"kinds": [3]})),
        Err(ErrorCode::Invalid)
    );

    let text = std::fs::read_to_string(dir.paths.state.join("logs").join("host.log")).unwrap();
    let lines: Vec<&str> = text
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|l| l.1)
        .collect();
    assert_eq!(lines, ["write_failed file=kinds.json why=io"]);
    assert!(!text.contains(dir.tmp.path().to_str().unwrap()), "{text}");
}

/// The table of the lists' ops, over the real adapters in the folders of `dir`.
fn lists_table(dir: &ConfigDir) -> OpTable {
    register_lists(OpTable::new(), &lists_of(dir))
}

/// One catalog entry without a note.
fn model(id: &str, label: &str, group: &str, window: u32) -> Value {
    json!({"id": id, "label": label, "group": group, "window": window})
}

#[test]
fn pos_models_list_answers_the_catalog() {
    let dir = ConfigDir::new();
    let million = 1_000_000;
    let small = 200_000;
    let mut models = vec![
        model("claude-fable-5-2", "Fable 5.2", "latest", million),
        model("claude-opus-5-6", "Opus 5.6", "latest", million),
        model("claude-sonnet-5-6", "Sonnet 5.6", "latest", million),
        model("claude-haiku-5-5", "Haiku 5.5", "latest", million),
        model("best", "Best available", "alias", million),
        model("fable", "Fable (latest)", "alias", million),
        model("opus", "Opus (latest)", "alias", million),
        model("sonnet", "Sonnet (latest)", "alias", million),
        model("haiku", "Haiku (latest)", "alias", million),
        model("opusplan", "Opus plan, Sonnet build", "alias", million),
        model("opus[1m]", "Opus, 1M context", "alias", million),
        model("sonnet[1m]", "Sonnet, 1M context", "alias", million),
        model("claude-fable-5-1", "Fable 5.1", "older", million),
        model("claude-fable-5", "Fable 5", "older", million),
        model("claude-opus-5-5", "Opus 5.5", "older", million),
        model("claude-opus-5", "Opus 5", "older", million),
        model("claude-sonnet-5-5", "Sonnet 5.5", "older", million),
        model("claude-sonnet-5", "Sonnet 5", "older", million),
        model("claude-opus-4-6", "Opus 4.6", "older", small),
        model("claude-sonnet-4-6", "Sonnet 4.6", "older", small),
        model("claude-sonnet-4-5", "Sonnet 4.5", "older", small),
        model("claude-haiku-4-5", "Haiku 4.5", "older", small),
    ];
    models[9]["note"] = json!("Opus in plan mode, Sonnet otherwise");

    assert_eq!(
        run(&lists_table(&dir), OpName::ModelsList, json!({})),
        Ok(json!({"models": models}))
    );
}

#[test]
fn pos_modes_list_and_templates_list_answer_in_their_shape() {
    let dir = ConfigDir::new();
    let templates = dir.paths.templates_dir();
    std::fs::create_dir(&templates).unwrap();
    std::fs::write(templates.join("a.md"), "text").unwrap();
    let table = lists_table(&dir);

    assert_eq!(
        run(&table, OpName::ModesList, json!({})),
        Ok(json!({"modes": ["default", "manual", "acceptEdits", "plan", "auto", "dontAsk"]}))
    );
    assert_eq!(
        run(&table, OpName::TemplatesList, json!({})),
        Ok(json!({"templates": ["a.md"]}))
    );
}

/// The answer of the two kinds ops: the built-ins, then `own`, and no warning.
fn kinds_answer(own: &[Value]) -> Value {
    let looks = [
        ("coder", "Coder", "terminal", "builder"),
        ("reviewer", "Reviewer", "eye", "reasoner"),
        ("tester", "Tester", "check", "builder"),
        ("designer", "Designer", "layers", "reasoner"),
        ("scout", "Scout", "search", "scout"),
        ("writer", "Writer", "pencil", "builder"),
        ("agent", "Agent", "bot", "builder"),
    ];
    let mut kinds: Vec<Value> = looks
        .iter()
        .map(|(name, label, icon, role)| {
            json!({"name": name, "label": label, "icon": icon, "role": role, "builtin": true})
        })
        .collect();
    kinds.extend_from_slice(own);
    json!({"kinds": kinds, "warnings": []})
}

#[test]
fn pos_kinds_list_and_save_answer_in_their_shape() {
    let dir = ConfigDir::new();
    let table = lists_table(&dir);
    let args = json!({"kinds": [{"name": "a1", "label": "A1", "icon": "bot", "role": "scout"}]});
    let saved = kinds_answer(&[json!({"name": "a1", "label": "A1", "icon": "bot",
                                      "role": "scout", "builtin": false})]);

    assert_eq!(
        run(&table, OpName::KindsList, json!({})),
        Ok(kinds_answer(&[]))
    );
    assert_eq!(run(&table, OpName::KindsSave, args), Ok(saved.clone()));
    assert_eq!(run(&table, OpName::KindsList, json!({})), Ok(saved));
}

#[test]
fn neg_the_kinds_ops_refuse_a_missing_or_stray_argument() {
    let dir = ConfigDir::new();
    let table = lists_table(&dir);
    for (op, args) in [
        (OpName::KindsList, json!({"x": 1})),
        (OpName::KindsList, json!([])),
        (OpName::KindsSave, json!({})),
        (OpName::KindsSave, json!({"kinds": 3})),
        (OpName::KindsSave, json!({"kinds": [], "x": 1})),
        (OpName::KindsSave, json!([])),
    ] {
        assert_eq!(
            run(&table, op, args.clone()),
            Err(ErrorCode::Invalid),
            "{args}"
        );
    }
    assert!(!dir.paths.kinds_file().exists());
}

#[test]
fn neg_a_list_takes_no_argument() {
    let dir = ConfigDir::new();
    let table = lists_table(&dir);
    for op in [OpName::ModelsList, OpName::ModesList, OpName::TemplatesList] {
        for args in [json!({"x": 1}), json!([])] {
            assert_eq!(
                run(&table, op, args.clone()),
                Err(ErrorCode::Invalid),
                "{} {args}",
                op.as_str()
            );
        }
    }
}
