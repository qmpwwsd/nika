//! Tests of `item.set`, over the real project list and settings.

#![expect(
    clippy::needless_pass_by_value,
    reason = "the helpers take the JSON a test writes in place"
)]

use std::fs;
use std::path::Path;
use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ops::OpName;
use serde_json::{Map, Value, json};

use super::{Setup, UNLISTED, call, error, not_found};
use crate::features::extensions::domain::PluginError;
use crate::features::extensions::infra::fake::FakeLibrary;
use crate::shared::optable::OpTable;

mod writes;

fn set(
    table: &OpTable,
    scope: &str,
    kind: &str,
    name: &str,
    state: Value,
) -> Result<Value, ErrorBody> {
    let args = json!({"scope": scope, "kind": kind, "name": name, "state": state});
    call(table, OpName::ItemSet, args)
}

fn refused(reason: &str) -> ErrorBody {
    error(ErrorCode::Conflict, Some(reason), None)
}

fn invalid(field: &str, why: &str) -> ErrorBody {
    let detail = json!({"field": field, "why": why});
    error(ErrorCode::Invalid, None, Some(detail))
}

fn put_skill(skills: &Path, folder: &str) {
    let folder = skills.join(folder);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("SKILL.md"), "---\ndescription: d\n---\n").unwrap();
}

fn user_skill(setup: &Setup, folder: &str) {
    put_skill(&setup.claude().join("skills"), folder);
}

fn level(plugins: Value, skills: Value) -> Value {
    json!({"plugins": plugins, "skills": skills})
}

fn nothing() -> Value {
    level(json!({}), json!({}))
}

/// The answer of a change in the settings.
fn of_settings(settings: Value) -> Value {
    json!({"settings": settings, "own": null, "effective": null})
}

/// `count` entries named `<stem><n><tail>`, each on.
fn entries(stem: &str, tail: &str, count: usize) -> Value {
    let map: Map<String, Value> = (0..count)
        .map(|n| (format!("{stem}{n}{tail}"), json!("on")))
        .collect();
    Value::Object(map)
}

#[test]
fn pos_a_state_is_set_changed_and_cleared_in_settings() {
    let setup = Setup::new();
    setup.plugin("p@m", "{}");
    user_skill(&setup, "mine");
    let table = setup.real_table();

    for state in ["on", "off"] {
        let answer = set(&table, "settings", "plugin", "p@m", json!(state)).unwrap();
        assert_eq!(answer, of_settings(level(json!({"p@m": state}), json!({}))));
        assert_eq!(
            setup.dir.doc()["defaults"]["plugins"],
            json!({"p@m": state})
        );
    }
    let answer = set(&table, "settings", "plugin", "p@m", Value::Null).unwrap();
    assert_eq!(answer, of_settings(nothing()));
    assert_eq!(setup.dir.doc()["defaults"]["plugins"], json!({}));

    for state in ["on", "name-only", "user-invocable-only", "off"] {
        set(&table, "settings", "skill", "mine", json!(state)).unwrap();
        assert_eq!(
            setup.dir.doc()["defaults"]["skills"],
            json!({"mine": state})
        );
    }
    set(&table, "settings", "skill", "mine", Value::Null).unwrap();
    assert_eq!(setup.dir.doc()["defaults"]["skills"], json!({}));
}

#[test]
fn pos_a_projects_own_state_wins_and_clearing_it_gives_settings_back() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    setup.plugin("p@m", "{}");
    put_skill(&root.join(".claude/skills"), "theirs");
    let table = setup.real_table();
    set(&table, "settings", "plugin", "p@m", json!("on")).unwrap();

    let answer = set(&table, key.as_str(), "plugin", "p@m", json!("off")).unwrap();

    let settings = level(json!({"p@m": "on"}), json!({}));
    let expected = json!({
        "settings": settings,
        "own": level(json!({"p@m": "off"}), json!({})),
        "effective": level(json!({"p@m": {"state": "off", "from": "project"}}), json!({})),
    });
    assert_eq!(answer, expected);
    let stored = &setup.dir.doc()["perProject"][key.as_str()];
    assert_eq!(stored["plugins"], json!({"p@m": "off"}));

    let answer = set(&table, key.as_str(), "skill", "theirs", json!("name-only")).unwrap();
    assert_eq!(answer["own"]["skills"], json!({"theirs": "name-only"}));
    set(&table, key.as_str(), "skill", "theirs", Value::Null).unwrap();
    let answer = set(&table, key.as_str(), "plugin", "p@m", Value::Null).unwrap();

    let expected = json!({
        "settings": settings,
        "own": nothing(),
        "effective": level(json!({"p@m": {"state": "on", "from": "settings"}}), json!({})),
    });
    assert_eq!(answer, expected);
    // The last own setting took the project's whole entry with it.
    assert_eq!(setup.dir.doc()["perProject"], json!({}));
}

#[test]
fn pos_a_plugin_installed_for_another_project_is_found() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    let elsewhere = setup.dir.tmp.path().join("elsewhere");
    setup.installed(&json!({"p@m": [{"scope": "local", "projectPath": elsewhere}]}));

    for scope in ["settings", key.as_str()] {
        let answer = set(&setup.real_table(), scope, "plugin", "p@m", json!("on"));
        assert!(answer.is_ok(), "{scope}: {answer:?}");
    }
}

#[test]
fn neg_exactly_the_four_arguments() {
    let setup = Setup::new();
    let library = Arc::new(FakeLibrary::new(Err(PluginError::NotFound)));
    let table = setup.table_of(library.clone());
    let whole = json!({"scope": "settings", "kind": "plugin", "name": "p@m", "state": "on"});
    let shape = error(ErrorCode::Invalid, None, None);

    for field in ["scope", "kind", "name", "state"] {
        let mut args = whole.clone();
        args.as_object_mut().unwrap().remove(field);
        let answer = call(&table, OpName::ItemSet, args);
        assert_eq!(answer, Err(shape.clone()), "without {field}");
    }
    let mut args = whole.clone();
    args["path"] = json!("x");
    assert_eq!(call(&table, OpName::ItemSet, args), Err(shape.clone()));
    assert_eq!(call(&table, OpName::ItemSet, json!([])), Err(shape));
    assert_eq!(library.asked(), []);
    assert_eq!(setup.dir.config(), None);
}

#[test]
fn neg_arguments_in_order() {
    let setup = Setup::new();
    let library = Arc::new(FakeLibrary::new(Err(PluginError::NotFound)));
    let table = setup.table_of(library.clone());
    let kind = invalid("kind", "must be plugin or skill");
    let plugin_name = invalid("name", "must be <plugin>@<marketplace>");
    let skill_name = invalid("name", "must be a skill name");
    let plugin_state = invalid("state", "must be on, off or null");
    let skill_state = invalid(
        "state",
        "must be on, name-only, user-invocable-only, off or null",
    );
    let scope = invalid("scope", "must be settings or a project key");
    // `scope`, `kind`, `name` and `state` of each request. Each row is wrong in the named field
    // and in all that are judged after it.
    let rows = [
        (json!([5, "hook", "", "maybe"]), kind),
        (json!([5, "plugin", "a", "maybe"]), plugin_name),
        (json!([5, "skill", "a:b", 1]), skill_name),
        (
            json!([5, "plugin", "p@m", "name-only"]),
            plugin_state.clone(),
        ),
        (json!([5, "plugin", "p@m", "maybe"]), plugin_state),
        (json!([5, "skill", "a", "maybe"]), skill_state),
        (json!([5, "plugin", "p@m", "on"]), scope.clone()),
        (json!(["../x", "plugin", "p@m", null]), scope),
        (json!([UNLISTED, "plugin", "p@m", "on"]), not_found()),
        (json!([UNLISTED, "skill", "a", null]), not_found()),
    ];
    for (row, expected) in rows {
        let args = json!({"scope": row[0], "kind": row[1], "name": row[2], "state": row[3]});
        let answer = call(&table, OpName::ItemSet, args.clone());
        assert_eq!(answer, Err(expected), "{args}");
    }
    assert_eq!(library.asked(), []);
    assert_eq!(setup.dir.config(), None);
}

#[test]
fn neg_items_nika_cannot_find() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    // The plugin `p@m` brings the skill `brought`.
    let folder = setup.plugin("p@m", "{}");
    put_skill(&folder.join("skills"), "brought");
    put_skill(&root.join(".claude/skills"), "theirs");
    let table = setup.real_table();
    let before = setup.dir.config();

    for scope in ["settings", key.as_str()] {
        for (kind, name, reason) in [
            ("plugin", "other@m", "not-installed"),
            ("skill", "brought", "plugin-skill"),
            ("skill", "unknown", "skill-missing"),
        ] {
            let answer = set(&table, scope, kind, name, json!("off"));
            assert_eq!(answer, Err(refused(reason)), "{scope} {name}");
        }
    }
    let answer = set(&table, "settings", "skill", "theirs", json!("off"));
    assert_eq!(answer, Err(refused("skill-missing")));
    assert_eq!(setup.dir.config(), before);

    // A skill that only a second listed project has is missing in the first one's scope.
    let other = setup.dir.tmp.path().join("other");
    put_skill(&other.join(".claude/skills"), "elsewhere");
    let other = other.to_str().unwrap();
    let other = setup.projects.add(other).unwrap().project.key;
    let before = setup.dir.config();
    let answer = set(&table, key.as_str(), "skill", "elsewhere", json!("off"));
    assert_eq!(answer, Err(refused("skill-missing")));
    assert_eq!(setup.dir.config(), before);
    set(&table, other.as_str(), "skill", "elsewhere", json!("off")).unwrap();
}

#[test]
fn pos_an_item_that_is_gone_can_still_be_cleared_or_changed() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    let gone = level(json!({"gone@m": "on"}), json!({"gone": "off"}));
    setup.states(&key, &gone, &gone);
    let table = setup.real_table();

    for scope in ["settings", key.as_str()] {
        set(&table, scope, "plugin", "gone@m", json!("off")).unwrap();
        set(&table, scope, "skill", "gone", json!("name-only")).unwrap();
        set(&table, scope, "plugin", "gone@m", Value::Null).unwrap();
        set(&table, scope, "skill", "gone", Value::Null).unwrap();
    }

    assert_eq!(setup.dir.doc()["defaults"], nothing());
    assert_eq!(setup.dir.doc()["perProject"], json!({}));
}

#[test]
fn neg_a_clear_of_nothing_writes_nothing_and_looks_for_nothing() {
    let setup = Setup::new();
    let library = Arc::new(FakeLibrary::new(Err(PluginError::NotFound)));
    let table = setup.table_of(library.clone());

    let answer = set(&table, "settings", "plugin", "p@m", Value::Null);

    assert_eq!(answer, Ok(of_settings(nothing())));
    assert_eq!(setup.dir.config(), None);
    assert_eq!(library.asked(), []);
}

#[test]
fn neg_the_201st_item_is_refused_and_nothing_is_written() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    let settings = level(entries("p", "@m", 200), json!({}));
    let own = level(json!({}), entries("s", "", 200));
    setup.states(&key, &settings, &own);
    setup.installed(&json!({"new@m": [{"scope": "user"}]}));
    user_skill(&setup, "new");
    let table = setup.real_table();
    let before = setup.dir.config();
    let full = invalid("name", "more than 200 entries");

    let answer = set(&table, "settings", "plugin", "new@m", json!("on"));
    assert_eq!(answer, Err(full.clone()));
    let answer = set(&table, key.as_str(), "skill", "new", json!("on"));
    assert_eq!(answer, Err(full));
    assert_eq!(setup.dir.config(), before);

    // The other kind of a level still takes one, and a full map may still change.
    set(&table, "settings", "skill", "new", json!("on")).unwrap();
    set(&table, key.as_str(), "plugin", "new@m", json!("on")).unwrap();
    set(&table, "settings", "plugin", "p0@m", json!("off")).unwrap();
    set(&table, key.as_str(), "skill", "s0", Value::Null).unwrap();
    set(&table, key.as_str(), "skill", "new", json!("on")).unwrap();
}

#[test]
fn neg_reserved_names_never_reach_the_file() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    for name in ["constructor", "prototype", "__proto__"] {
        user_skill(&setup, name);
    }
    let table = setup.real_table();
    let before = setup.dir.config();

    for name in ["constructor", "prototype", "__proto__"] {
        for scope in ["settings", key.as_str()] {
            for state in [json!("off"), Value::Null] {
                let answer = set(&table, scope, "skill", name, state.clone());
                let expected = invalid("name", "must be a skill name");
                assert_eq!(answer, Err(expected), "{name}");
                let answer = set(&table, scope, "plugin", name, state);
                let expected = invalid("name", "must be <plugin>@<marketplace>");
                assert_eq!(answer, Err(expected), "{name}");
            }
        }
    }
    assert_eq!(setup.dir.config(), before);
}
