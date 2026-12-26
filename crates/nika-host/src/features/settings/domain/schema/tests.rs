use serde_json::{Map, Value, json};

use super::*;

/// One bad value per row: its path, its JSON text and the warning it gives.
const BAD_VALUES: &[(&str, &str, &str)] = &[
    (
        "permissionMode",
        r#""bypassPermissions""#,
        "permissionMode: bypassPermissions is never allowed; default used",
    ),
    (
        "permissionMode",
        r#""root""#,
        "permissionMode: must be default, manual, acceptEdits, plan, auto or dontAsk; default used",
    ),
    (
        "limits.maxAgents",
        "0",
        "limits.maxAgents: must be an integer from 1 to 8; default used",
    ),
    (
        "limits.maxAgents",
        "9",
        "limits.maxAgents: must be an integer from 1 to 8; default used",
    ),
    (
        "limits.maxAgents",
        "2.5",
        "limits.maxAgents: must be an integer from 1 to 8; default used",
    ),
    (
        "limits.maxAgents",
        "2.0",
        "limits.maxAgents: must be an integer from 1 to 8; default used",
    ),
    (
        "compaction.enabled",
        "1",
        "compaction.enabled: must be true or false; default used",
    ),
    (
        "compaction.pct",
        "19",
        "compaction.pct: must be an integer from 20 to 95; default used",
    ),
    (
        "compaction.pct",
        "96",
        "compaction.pct: must be an integer from 20 to 95; default used",
    ),
    (
        "compaction.pct",
        "80.5",
        "compaction.pct: must be an integer from 20 to 95; default used",
    ),
    (
        "compaction.window",
        "300000",
        "compaction.window: must be 200000, 400000, 1000000 or \"model\"; default used",
    ),
    (
        "attachments.keepDays",
        "0",
        "attachments.keepDays: must be an integer from 1 to 30; default used",
    ),
    (
        "attachments.keepDays",
        "31",
        "attachments.keepDays: must be an integer from 1 to 30; default used",
    ),
    (
        "ui.theme",
        r#""blue""#,
        "ui.theme: must be system, light or dark; default used",
    ),
    (
        "ui.singleKeyShortcuts",
        r#""yes""#,
        "ui.singleKeyShortcuts: must be true or false; default used",
    ),
    (
        "ui.sidebar",
        r#""x""#,
        "ui.sidebar: must be full or rail; default used",
    ),
    (
        "terminal.engine",
        r#""kitty""#,
        "terminal.engine: must be xterm or ghostty; default used",
    ),
    (
        "terminal.theme",
        r#""dracula""#,
        "terminal.theme: unknown theme; default used",
    ),
    (
        "models.builder",
        r#""gpt 4""#,
        "models.builder: must be a Claude model id or alias; default used",
    ),
    (
        "remoteControl.enabled",
        r#""on""#,
        "remoteControl.enabled: must be true or false; default used",
    ),
    (
        "remoteControl.prefix",
        r#""-x""#,
        "remoteControl.prefix: must be empty or a prefix of a-z, 0-9 and -; default used",
    ),
    (
        "rules.localTemplate",
        r#""../x.md""#,
        "rules.localTemplate: must be a template name or null; default used",
    ),
    (
        "defaults.plugins",
        r#"["a@b"]"#,
        "defaults.plugins: must be an object; default used",
    ),
];

fn read(doc: &Value) -> (Settings, Vec<String>) {
    let mut warnings = Vec::new();
    let settings = settings_from(doc.as_object().unwrap(), &mut warnings);
    (settings, warnings)
}

/// Every key set to a valid value that is not the default.
fn full() -> Value {
    json!({
        "models": {
            "orchestrator": "opus", "reasoner": "claude-haiku-5-5",
            "builder": "claude-fable-5-1[1m]", "scout": "sonnet"
        },
        "remoteControl": {"enabled": true, "prefix": "demo"},
        "permissionMode": "plan",
        "limits": {"maxAgents": 2},
        "defaults": {
            "plugins": {"a@b": "on", "c@d": "off"},
            "skills": {"s1": "name-only", "s2": "user-invocable-only"}
        },
        "rules": {"localTemplate": "base.md"},
        "ui": {
            "theme": "light", "singleKeyShortcuts": false, "sidebar": "rail",
            "pageWidth": "full", "density": "compact", "sessionView": "chat"
        },
        "compaction": {"enabled": false, "pct": 55, "window": "model"},
        "attachments": {"keepDays": 3},
        "terminal": {"engine": "ghostty", "theme": "tokyo-night-day"},
        "host": {"afterRestart": "resume"},
        "notifications": {"needsYou": false, "workflowFailed": false}
    })
}

/// Sets the value at `path`, one key or `group.key`.
fn set(doc: &mut Value, path: &str, value: Value) {
    match path.split_once('.') {
        Some((group, key)) => doc[group][key] = value,
        None => doc[path] = value,
    }
}

/// The value at `path` of the default settings.
fn default_at(path: &str) -> Value {
    let defaults = Value::Object(settings_to(&Settings::default()));
    match path.split_once('.') {
        Some((group, key)) => defaults[group][key].clone(),
        None => defaults[path].clone(),
    }
}

fn round_trips(doc: &Value) {
    let (settings, warnings) = read(doc);
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(&Value::Object(settings_to(&settings)), doc);
}

#[test]
fn pos_defaults() {
    let mut w = Vec::new();
    let s = settings_from(&Map::new(), &mut w);
    assert_eq!(w, Vec::<String>::new());
    assert_eq!(s, Settings::default());
    assert_eq!(
        Value::Object(settings_to(&s)),
        json!({
            "models": {
                "orchestrator": "claude-fable-5-1", "reasoner": "claude-opus-5-6",
                "builder": "claude-sonnet-5-6", "scout": "claude-haiku-5-5"
            },
            "remoteControl": {"enabled": false, "prefix": ""},
            "permissionMode": "default",
            "limits": {"maxAgents": 5},
            "defaults": {"plugins": {}, "skills": {}},
            "rules": {"localTemplate": null},
            "ui": {
                "theme": "system", "singleKeyShortcuts": true, "sidebar": "full",
                "pageWidth": "compact", "density": "comfortable", "sessionView": "split"
            },
            "compaction": {"enabled": true, "pct": 80, "window": 400_000},
            "attachments": {"keepDays": 7},
            "terminal": {"engine": "xterm", "theme": "nika"},
            "host": {"afterRestart": "ask"},
            "notifications": {"needsYou": true, "workflowFailed": true}
        })
    );
}

#[test]
fn pos_the_keys_are_the_twelve_of_the_table() {
    let mut keys = SETTINGS_KEYS;
    keys.sort_unstable();
    let written = settings_to(&Settings::default());
    assert_eq!(written.keys().collect::<Vec<_>>(), keys);
    assert_eq!(
        SETTINGS_KEYS,
        [
            "models",
            "remoteControl",
            "permissionMode",
            "limits",
            "defaults",
            "rules",
            "ui",
            "compaction",
            "attachments",
            "terminal",
            "host",
            "notifications"
        ]
    );
}

#[test]
fn pos_the_written_default_document_reads_back_equal() {
    let written = Value::Object(settings_to(&Settings::default()));

    let (settings, warnings) = read(&written);

    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(settings, Settings::default());
}

#[test]
fn pos_a_full_valid_document_round_trips_with_no_warning() {
    round_trips(&full());
    let (settings, _) = read(&full());
    let (again, warnings) = read(&Value::Object(settings_to(&settings)));
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(again, settings);
}

#[test]
fn pos_every_terminal_engine_and_theme_round_trips() {
    for engine in ["xterm", "ghostty"] {
        for theme in [
            "nika",
            "catppuccin-latte",
            "catppuccin-frappe",
            "catppuccin-macchiato",
            "catppuccin-mocha",
            "tokyo-night-night",
            "tokyo-night-storm",
            "tokyo-night-moon",
            "tokyo-night-day",
        ] {
            let mut doc = full();
            doc["terminal"] = json!({"engine": engine, "theme": theme});
            round_trips(&doc);
        }
    }
}

#[test]
fn pos_compaction_windows_and_pct_edges_and_keep_days_edges() {
    for (path, value) in [
        ("compaction.window", json!(200_000)),
        ("compaction.window", json!(400_000)),
        ("compaction.window", json!(1_000_000)),
        ("compaction.window", json!("model")),
        ("compaction.pct", json!(20)),
        ("compaction.pct", json!(95)),
        ("attachments.keepDays", json!(1)),
        ("attachments.keepDays", json!(30)),
        ("limits.maxAgents", json!(1)),
        ("limits.maxAgents", json!(8)),
        ("remoteControl.prefix", json!("")),
        ("rules.localTemplate", Value::Null),
    ] {
        let mut doc = full();
        set(&mut doc, path, value);
        round_trips(&doc);
    }
}

#[test]
fn neg_bad_values_fall_back_one_field_at_a_time() {
    for &(path, text, why) in BAD_VALUES {
        let mut doc = full();
        set(&mut doc, path, serde_json::from_str(text).unwrap());
        let (settings, warnings) = read(&doc);
        assert_eq!(warnings, [why], "{path}");
        let mut expected = full();
        set(&mut expected, path, default_at(path));
        assert_eq!(Value::Object(settings_to(&settings)), expected, "{path}");
    }
}

#[test]
fn neg_unknown_group_keys_and_non_object_groups() {
    let (settings, warnings) = read(&json!({"ui": {"theme": "dark", "zz": 1}}));
    assert_eq!(warnings, ["unknown key ui.zz dropped"]);
    assert_eq!(settings.ui.theme, Theme::Dark);

    let (settings, warnings) = read(&json!({"ui": 3}));
    assert_eq!(warnings, ["ui: must be an object; defaults used"]);
    assert_eq!(settings, Settings::default());

    // A key is shown cleaned and cut to 40 characters.
    let long = format!("\u{1b}[31m{}", "k".repeat(60));
    let (_, warnings) = read(&json!({"limits": {long: 1}}));
    assert_eq!(
        warnings,
        [format!("unknown key limits.{} dropped", "k".repeat(40))]
    );
}

#[test]
fn neg_item_maps_drop_bad_entries_and_oversize_maps() {
    let (settings, warnings) = read(&json!({"defaults": {"plugins": {
        "a b": "on", "x@y": "maybe", "ok@m": "off"
    }}}));
    assert_eq!(
        warnings,
        [
            "defaults.plugins: entry a b dropped",
            "defaults.plugins: entry x@y dropped"
        ]
    );
    assert_eq!(
        Value::Object(settings_to(&settings))["defaults"]["plugins"],
        json!({"ok@m": "off"})
    );

    let many: Map<String, Value> = (0..201).map(|i| (format!("s{i}"), json!("on"))).collect();
    let (settings, warnings) = read(&json!({"defaults": {"skills": many}}));
    assert_eq!(
        warnings,
        ["defaults.skills: more than 200 entries; dropped"]
    );
    assert_eq!(settings.defaults.skills.len(), 0);
}

#[test]
fn neg_reserved_item_names_are_dropped() {
    let (settings, warnings) = read(&json!({"defaults": {
        "plugins": {"__proto__": "on"},
        "skills": {"__proto__": "on", "constructor": "on", "prototype": "off", "kept": "on"}
    }}));
    assert_eq!(
        warnings,
        [
            "defaults.plugins: entry __proto__ dropped",
            "defaults.skills: entry __proto__ dropped",
            "defaults.skills: entry constructor dropped",
            "defaults.skills: entry prototype dropped"
        ]
    );
    assert_eq!(
        Value::Object(settings_to(&settings))["defaults"],
        json!({"plugins": {}, "skills": {"kept": "on"}})
    );
}
