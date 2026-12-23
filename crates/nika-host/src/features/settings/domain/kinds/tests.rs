//! Tests of the rules of the user's agent kinds.

use nika_kernel::error::ErrorCode;
use nika_kernel::ids::{BUILTIN_KINDS, KindIcon, KindName, ModelRole};
use serde_json::{Value, json};

use super::*;
use crate::shared::pipeline::invalid_field;

fn good(name: &str) -> Value {
    json!({"name": name, "label": "A1", "icon": "bot", "role": "builder"})
}

/// [`good`] with `field` set to `value`.
fn with(field: &str, value: Value) -> Value {
    let mut entry = good("b1");
    entry[field] = value;
    entry
}

/// [`good`] without `field`.
fn without(field: &str) -> Value {
    let mut entry = good("b1");
    entry.as_object_mut().unwrap().remove(field);
    entry
}

/// Bad entries and the field each is refused for.
fn bad_entries() -> Vec<(Value, &'static str)> {
    vec![
        (json!(3), "keys"),
        (with("x", json!(1)), "keys"),
        (with("name", json!("coder")), "name"),
        (with("name", json!("Bad")), "name"),
        (with("name", json!(3)), "name"),
        (without("name"), "name"),
        (with("label", json!("\u{1b}[31m")), "label"),
        (with("label", json!("a\u{200b}b")), "label"),
        (with("label", json!(" a")), "label"),
        (with("label", json!("a".repeat(41))), "label"),
        (without("label"), "label"),
        (with("icon", json!("sparkle")), "icon"),
        (without("icon"), "icon"),
        (with("role", json!("boss")), "role"),
        (without("role"), "role"),
    ]
}

fn names(kinds: &[Kind]) -> Vec<&str> {
    kinds.iter().map(|kind| kind.name.as_str()).collect()
}

fn load(entries: &[Value]) -> (Vec<Kind>, Vec<String>) {
    let mut warnings = Vec::new();
    let kinds = kinds_from(&json!({"version": 1, "kinds": entries}), &mut warnings);
    (kinds, warnings)
}

#[test]
fn pos_builtin_icons_and_roles_parse() {
    for (name, (_, icon, role)) in BUILTIN_KINDS.iter().zip(BUILTIN_LOOK) {
        assert!(KindName::parse(name).is_ok());
        assert!(KindIcon::parse(icon).is_ok());
        assert!(ModelRole::parse(role).is_ok());
    }
    assert_eq!(names(&builtins()), BUILTIN_KINDS);
}

#[test]
fn pos_the_builtins_look_as_proposed() {
    let looks: Vec<(&str, &str, &str)> = BUILTIN_LOOK.to_vec();
    assert_eq!(
        looks,
        [
            ("Coder", "terminal", "builder"),
            ("Reviewer", "eye", "reasoner"),
            ("Tester", "check", "builder"),
            ("Designer", "layers", "reasoner"),
            ("Scout", "search", "scout"),
            ("Writer", "pencil", "builder"),
            ("Agent", "bot", "builder"),
        ]
    );
}

#[test]
fn pos_good_entries_are_kept_in_their_order_by_load_and_save() {
    let full = json!({"name": "data-analyst", "label": "a".repeat(40), "icon": "map",
                      "role": "orchestrator"});
    let entries = vec![good("z1"), full];

    let (kinds, warnings) = load(&entries);
    let saved = kinds_for_save(&json!({"kinds": entries})).unwrap();

    assert_eq!(warnings, [] as [&str; 0]);
    assert_eq!(names(&kinds), ["z1", "data-analyst"]);
    assert_eq!(saved, kinds);
    assert_eq!(serde_json::to_value(&kinds).unwrap(), json!(entries));
}

#[test]
fn neg_bad_kind_entries_are_dropped_one_by_one() {
    let entries = vec![
        good("a1"),
        with("name", json!("coder")),
        with("name", json!("Bad")),
        good("a1"),
        with("icon", json!("sparkle")),
        with("role", json!("boss")),
        with("label", json!("\u{1b}[31m")),
        with("label", json!("a\u{200b}b")),
        with("x", json!(1)),
        json!(3),
    ];

    let (kinds, warnings) = load(&entries);

    assert_eq!(names(&kinds), ["a1"]);
    let expected: Vec<String> = (1..=9)
        .map(|n| format!("kinds entry {n} dropped"))
        .collect();
    assert_eq!(warnings, expected);
}

#[test]
fn neg_save_refuses_the_same_values() {
    for (entry, field) in bad_entries() {
        let error = kinds_for_save(&json!({"kinds": [entry]})).unwrap_err();

        assert_eq!(error.code, ErrorCode::Invalid, "{entry}");
        assert_eq!(
            error.detail,
            Some(json!({"index": 0, "field": field})),
            "{entry}"
        );
    }
}

#[test]
fn neg_save_names_the_first_bad_entry_and_the_first_bad_field() {
    let worst = json!({"name": "Bad", "label": "", "icon": "no", "role": "no"});

    let repeated = kinds_for_save(&json!({"kinds": [good("a1"), good("a1")]})).unwrap_err();
    let first_field = kinds_for_save(&json!({"kinds": [good("a1"), worst, json!(3)]})).unwrap_err();

    assert_eq!(repeated.detail, Some(json!({"index": 1, "field": "name"})));
    assert_eq!(
        first_field.detail,
        Some(json!({"index": 1, "field": "name"}))
    );
}

/// The fields after the name are judged in the order label, icon, role: each case fails when the
/// two fields it names are swapped.
#[test]
fn neg_save_judges_the_label_before_the_icon_and_the_icon_before_the_role() {
    for (entry, first) in [
        (
            json!({"name": "b1", "label": "", "icon": "no", "role": "no"}),
            "label",
        ),
        (
            json!({"name": "b1", "label": "A1", "icon": "no", "role": "no"}),
            "icon",
        ),
    ] {
        let error = kinds_for_save(&json!({"kinds": [entry]})).unwrap_err();

        assert_eq!(
            error.detail,
            Some(json!({"index": 0, "field": first})),
            "{entry}"
        );
    }
}

#[test]
fn neg_more_than_32_on_load_keeps_the_first_32() {
    let entries: Vec<Value> = (0..33).map(|n| good(&format!("u{n:02}"))).collect();

    let (kinds, warnings) = load(&entries);

    let expected: Vec<String> = (0..32).map(|n| format!("u{n:02}")).collect();
    assert_eq!(names(&kinds), expected);
    assert_eq!(
        warnings,
        ["kinds: more than 32 entries; the first 32 are kept"]
    );
}

#[test]
fn neg_save_of_33_kinds_or_of_no_list_is_invalid() {
    let entries: Vec<Value> = (0..33).map(|n| good(&format!("u{n:02}"))).collect();

    assert_eq!(
        kinds_for_save(&json!({"kinds": entries})).unwrap_err(),
        invalid_field("kinds", "at most 32")
    );
    assert_eq!(
        kinds_for_save(&json!({"kinds": 3})).unwrap_err(),
        invalid_field("kinds", "must be a list")
    );
}
