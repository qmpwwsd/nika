use std::fmt::Debug;

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::*;
use crate::ids::KindName;

/// Each value reads back from its wire name, with `parse` and with serde.
fn round_trips<T>(all: &[T], as_str: fn(T) -> &'static str, parse: fn(&str) -> Result<T, IdError>)
where
    T: Copy + Debug + PartialEq + Serialize + DeserializeOwned,
{
    for &value in all {
        assert_eq!(parse(as_str(value)), Ok(value));
        let wire = serde_json::to_string(&value).unwrap();
        assert_eq!(wire, format!("\"{}\"", as_str(value)));
        assert_eq!(serde_json::from_str::<T>(&wire).unwrap(), value);
    }
}

#[test]
fn pos_choices_round_trip() {
    round_trips(
        &PermissionMode::ALL,
        PermissionMode::as_str,
        PermissionMode::parse,
    );
    round_trips(&SkillState::ALL, SkillState::as_str, SkillState::parse);
    round_trips(&PluginState::ALL, PluginState::as_str, PluginState::parse);
    round_trips(&ModelRole::ALL, ModelRole::as_str, ModelRole::parse);
    round_trips(&KindIcon::ALL, KindIcon::as_str, KindIcon::parse);
}

#[test]
fn pos_model_roles_order_as_listed() {
    let mut roles = [
        ModelRole::Scout,
        ModelRole::Builder,
        ModelRole::Orchestrator,
        ModelRole::Reasoner,
    ];
    roles.sort_unstable();
    assert_eq!(roles, ModelRole::ALL);
    assert_eq!(
        roles.map(ModelRole::as_str),
        ["orchestrator", "reasoner", "builder", "scout"]
    );
}

#[test]
fn pos_wire_names() {
    assert_eq!(
        PermissionMode::ALL.map(PermissionMode::as_str),
        [
            "default",
            "manual",
            "acceptEdits",
            "plan",
            "auto",
            "dontAsk"
        ]
    );
    assert_eq!(
        SkillState::ALL.map(SkillState::as_str),
        ["on", "name-only", "user-invocable-only", "off"]
    );
    assert_eq!(PluginState::ALL.map(PluginState::as_str), ["on", "off"]);
    assert_eq!(
        ModelRole::ALL.map(ModelRole::as_str),
        ["orchestrator", "reasoner", "builder", "scout"]
    );
    assert_eq!(
        KindIcon::ALL.map(KindIcon::as_str),
        [
            "edit", "check", "eye", "search", "pencil", "layers", "zap", "shield", "terminal",
            "activity", "reports", "tag", "message", "archive", "bot", "map"
        ]
    );
}

#[test]
fn neg_bypass_is_never_a_mode() {
    let e = PermissionMode::parse("bypassPermissions").unwrap_err();
    assert_eq!((e.what, e.why), ("permission mode", "never allowed"));
    for t in ["Default", "accept-edits", "", "bypass"] {
        assert!(PermissionMode::parse(t).is_err(), "{t}");
    }
    assert!(serde_json::from_str::<PermissionMode>(r#""bypassPermissions""#).is_err());
}

#[test]
fn neg_choices_refuse_other_names_without_echoing_them() {
    for message in [
        SkillState::parse("SECRET").unwrap_err().to_string(),
        PluginState::parse("SECRET").unwrap_err().to_string(),
        ModelRole::parse("SECRET").unwrap_err().to_string(),
        KindIcon::parse("SECRET").unwrap_err().to_string(),
    ] {
        assert!(!message.contains("SECRET"), "{message}");
    }
}

#[test]
fn pos_builtin_kinds_are_kind_names() {
    for k in BUILTIN_KINDS {
        assert!(KindName::parse(k).is_ok());
    }
    assert_eq!(
        BUILTIN_KINDS,
        [
            "coder", "reviewer", "tester", "designer", "scout", "writer", "agent"
        ]
    );
}
