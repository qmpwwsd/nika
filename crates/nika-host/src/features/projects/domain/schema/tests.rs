use nika_kernel::ids::ProjectKey;
use serde_json::{Map, Value, json};

use super::*;
use crate::shared::demo_project;

const SID: &str = "11111111-1111-4111-8111-111111111111";
const RUN: &str = "0123456789abcdef";

/// Knows the demo project and nothing else.
fn key_of(dir: &str) -> Option<ProjectKey> {
    (dir == demo_project::DIR).then(demo_project::key)
}

struct Read {
    doc: ProjectsDoc,
    warnings: Vec<String>,
    dropped: Vec<&'static str>,
}

fn read(value: &Value) -> Read {
    let (mut warnings, mut dropped) = (Vec::new(), Vec::new());
    let doc = projects_from(
        value.as_object().unwrap(),
        &key_of,
        &mut warnings,
        &mut dropped,
    );
    Read {
        doc,
        warnings,
        dropped,
    }
}

fn demo_key() -> String {
    demo_project::key().as_str().to_owned()
}

fn entry() -> Value {
    json!({"key": demo_key(), "dir": demo_project::DIR, "name": "demo",
           "addedAt": "2026-01-01T00:00:00.000Z"})
}

/// A document whose one per-project entry is `config`.
fn per_project(config: Value) -> Value {
    let mut entries = Map::new();
    entries.insert(demo_key(), config);
    json!({"projects": [], "perProject": entries})
}

/// What is written for the demo project, `null` when it has no entry.
fn written(read: &Read) -> Value {
    Value::Object(projects_to(&read.doc))["perProject"][demo_key()].clone()
}

#[test]
fn pos_a_full_document_round_trips_with_no_warning() {
    let mut doc = per_project(json!({
        "plugins": {"a@b": "on"}, "skills": {"s1": "off"}, "orchestratorSessionId": SID,
        "orchestratorRun": RUN, "models": {"builder": "claude-sonnet-5-5"},
        "permissionMode": "plan", "maxAgents": 2
    }));
    doc["projects"] = json!([entry()]);
    let got = read(&doc);
    assert_eq!(got.warnings, Vec::<String>::new());
    assert_eq!(got.dropped, Vec::<&str>::new());
    assert_eq!(Value::Object(projects_to(&got.doc)), doc);
}

#[test]
fn pos_an_entry_without_added_at_or_with_40_characters_round_trips() {
    let mut without = entry();
    without.as_object_mut().unwrap().remove("addedAt");
    let mut long = entry();
    long["addedAt"] = json!("x".repeat(40));
    for entry in [without, long] {
        let doc = json!({"projects": [entry], "perProject": {}});
        let got = read(&doc);
        assert_eq!(got.warnings, Vec::<String>::new());
        assert_eq!(Value::Object(projects_to(&got.doc)), doc);
    }
}

#[test]
fn neg_bad_project_entries_are_dropped_one_by_one() {
    let with = |field: &str, value: Value| {
        let mut bad = entry();
        bad[field] = value;
        bad
    };
    let doc = json!({"projects": [
        with("key", json!("2222222222222222")),
        with("dir", json!("work/demo")),
        with("name", json!("a\u{1b}[31mb")),
        entry(),
        "x",
        with("addedAt", json!(7)),
    ]});
    let got = read(&doc);
    assert_eq!(got.warnings, ["projects entry dropped"; 5]);
    assert_eq!(
        Value::Object(projects_to(&got.doc))["projects"],
        json!([entry()])
    );
}

#[test]
fn neg_a_relative_folder_and_a_long_added_at_are_refused() {
    // A key rule that takes any folder, so only the entry's own checks can refuse it.
    let any = |_: &str| Some(demo_project::key());
    let mut relative = entry();
    relative["dir"] = json!("work/demo");
    let mut long = entry();
    long["addedAt"] = json!("x".repeat(41));
    for bad in [relative, long] {
        let doc = json!({"projects": [bad]});
        let (mut warnings, mut dropped) = (Vec::new(), Vec::new());
        let got = projects_from(doc.as_object().unwrap(), &any, &mut warnings, &mut dropped);
        assert_eq!(warnings, ["projects entry dropped"], "{bad}");
        assert_eq!(got.projects, []);
    }
}

#[test]
fn neg_more_than_100_projects_drops_the_list() {
    // Folders of their own: two entries of one folder are one project.
    let folders: Vec<(String, ProjectKey)> = (0..101)
        .map(|i| demo_project::sibling(&format!("demo{i}")))
        .collect();
    let entries: Vec<Value> = folders
        .iter()
        .map(|(dir, key)| json!({"key": key.as_str(), "dir": dir, "name": "demo"}))
        .collect();
    let key_of = |dir: &str| {
        let found = folders.iter().find(|(listed, _)| listed == dir);
        found.map(|(_, key)| key.clone())
    };
    let read = |entries: &[Value]| {
        let mut warnings = Vec::new();
        let doc = json!({"projects": entries});
        let doc = doc.as_object().unwrap();
        let got = projects_from(doc, &key_of, &mut warnings, &mut Vec::new());
        (got.projects.len(), warnings)
    };

    let (kept, warnings) = read(&entries);
    assert_eq!(warnings, ["projects: more than 100 entries; dropped"]);
    assert_eq!(kept, 0);

    let (kept, warnings) = read(&entries[..100]);
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(kept, PROJECTS_MAX);
}

#[test]
fn neg_groups_of_the_wrong_shape_are_dropped() {
    let got = read(&json!({"projects": {}, "perProject": []}));
    assert_eq!(
        got.warnings,
        [
            "projects: must be a list; dropped",
            "perProject: must be an object; dropped"
        ]
    );
    assert_eq!(got.doc, ProjectsDoc::default());
}

#[test]
fn neg_per_project_bad_values_drop_only_that_field() {
    let got = read(&per_project(json!({
        "permissionMode": "bypassPermissions", "maxAgents": 9,
        "models": {"builder": "gpt 4", "boss": "opus"}, "orchestratorRun": RUN,
        "skills": {"s1": "on"}
    })));
    let at = format!("perProject.{}", demo_key());
    assert_eq!(
        got.warnings,
        [
            format!("{at}.permissionMode: bypassPermissions is never allowed; dropped"),
            format!("{at}.maxAgents: must be an integer from 1 to 8; dropped"),
            format!("{at}.models.builder: must be a Claude model id or alias; dropped"),
            format!("unknown key {at}.models.boss dropped"),
            format!("{at}.orchestratorRun: has no orchestrator; dropped"),
        ]
    );
    assert_eq!(written(&got), json!({"skills": {"s1": "on"}}));
}

#[test]
fn neg_every_other_bad_field_is_dropped_with_its_reason() {
    let got = read(&per_project(json!({
        "plugins": "a@b", "skills": {"constructor": "on", "bad name": "on", "kept": "off"},
        "orchestratorSessionId": SID, "orchestratorRun": "nope", "models": 3, "zz": 1
    })));
    let at = format!("perProject.{}", demo_key());
    assert_eq!(
        got.warnings,
        [
            format!("unknown key {at}.zz dropped"),
            format!("{at}.plugins: must be an object; dropped"),
            format!("{at}.skills: entry bad name dropped"),
            format!("{at}.skills: entry constructor dropped"),
            format!("{at}.models: must be an object; dropped"),
            format!("{at}.orchestratorRun: must be 16 lowercase hex digits; dropped"),
        ]
    );
    assert_eq!(
        written(&got),
        json!({"skills": {"kept": "off"}, "orchestratorSessionId": SID})
    );

    let got = read(&per_project(json!({"orchestratorSessionId": "x"})));
    assert_eq!(
        got.warnings,
        [format!(
            "{at}.orchestratorSessionId: must be a lowercase UUID; dropped"
        )]
    );
    assert_eq!(written(&got), Value::Null);
}

#[test]
fn neg_a_bad_key_or_a_non_object_entry_drops_the_entry() {
    let mut entries = Map::new();
    entries.insert("NOTAKEY".to_owned(), json!({"maxAgents": 2}));
    entries.insert(demo_key(), json!(3));
    let got = read(&json!({"perProject": entries}));
    // Byte order of the keys: where the demo key sorts depends on the OS it was made on.
    let mut expected = [
        format!("perProject.{}: dropped", demo_key()),
        "perProject.NOTAKEY: dropped".to_owned(),
    ];
    expected.sort_unstable();
    assert_eq!(got.warnings, expected);
    assert_eq!(got.doc.per_project.len(), 0);
}

#[test]
fn pos_legacy_plugin_lists_convert() {
    let mut legacy = Map::new();
    legacy.insert(demo_key(), json!(["a@b", "a@b"]));
    let legacy = json!({"perProject": legacy});
    let on = json!({"plugins": {"a@b": "on"}});

    let got = read(&json!({"plugins": legacy}));
    assert_eq!(got.warnings, Vec::<String>::new());
    assert_eq!(written(&got), on);

    let got = read(&per_project(json!({"plugins": ["a@b"]})));
    assert_eq!(got.warnings, Vec::<String>::new());
    assert_eq!(written(&got), on);

    // Both shapes: `perProject` wins and the legacy group goes without a word.
    let mut both = per_project(json!({"maxAgents": 2}));
    both["plugins"] = legacy;
    let got = read(&both);
    assert_eq!(got.warnings, Vec::<String>::new());
    assert_eq!(written(&got), json!({"maxAgents": 2}));
    assert!(!projects_to(&got.doc).contains_key("plugins"));
}

#[test]
fn neg_a_bad_legacy_plugin_list_is_dropped_whole() {
    let at = format!("perProject.{}.plugins", demo_key());
    let many: Vec<String> = (0..201).map(|i| format!("p{i}@m")).collect();
    for (list, why) in [
        (json!(["a@b", "bad name"]), "must be a list of plugin names"),
        (json!([1]), "must be a list of plugin names"),
        (json!(many), "more than 200 entries"),
    ] {
        let got = read(&per_project(json!({"plugins": list})));
        assert_eq!(got.warnings, [format!("{at}: {why}; dropped")]);
        assert_eq!(written(&got), Value::Null);
    }
}

/// Only a hand edit lists one folder twice; on Windows two spellings of a folder give one key.
#[test]
fn neg_a_second_entry_of_a_key_is_dropped() {
    let mut second = entry();
    second["name"] = json!("again");
    let mut doc = json!({});
    doc["projects"] = json!([entry(), second]);

    let got = read(&doc);

    assert_eq!(got.warnings, ["projects entry dropped"]);
    assert_eq!(got.doc.projects.len(), 1);
    assert_eq!(got.doc.projects[0].name, "demo");
}

#[test]
fn neg_bypass_permissions_is_refused_in_the_0_3_3_object_shape() {
    let mut legacy = Map::new();
    legacy.insert(
        demo_key(),
        json!({"permissionMode": "bypassPermissions", "maxAgents": 2}),
    );

    let got = read(&json!({"plugins": {"perProject": legacy}}));

    let at = format!("perProject.{}", demo_key());
    assert_eq!(
        got.warnings,
        [format!(
            "{at}.permissionMode: bypassPermissions is never allowed; dropped"
        )]
    );
    assert_eq!(written(&got), json!({"maxAgents": 2}));
}

#[test]
fn pos_pane_placement_is_reported_as_dropped() {
    let got = read(&per_project(
        json!({"panePlacement": "beside", "maxAgents": 2}),
    ));
    assert_eq!(got.warnings, Vec::<String>::new());
    assert_eq!(got.dropped, ["panePlacement"]);
    assert_eq!(written(&got), json!({"maxAgents": 2}));
}

#[test]
fn pos_an_empty_entry_is_not_kept() {
    for config in [json!({}), json!({"models": {}}), json!({"skills": {}})] {
        let got = read(&per_project(config));
        assert_eq!(got.warnings, Vec::<String>::new());
        assert_eq!(got.doc.per_project.len(), 0);
    }
}
