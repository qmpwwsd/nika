//! The shapes of commands, plugins, skills and states on the wire.

use serde_json::{from_value, json, to_value};

use super::*;
use crate::ids::{PluginName, PluginState, SkillName, SkillState};

#[test]
fn pos_the_shapes_survive_the_wire() {
    let command = CommandRow {
        name: "p:c".to_owned(),
        description: None,
        argument_hint: Some("<a>".to_owned()),
        source: "p".to_owned(),
        dialog: false,
    };
    let wire = json!({
        "name": "p:c", "description": null, "argument_hint": "<a>",
        "source": "p", "dialog": false,
    });
    assert_eq!(to_value(&command).unwrap(), wire);
    assert_eq!(from_value::<CommandRow>(wire).unwrap(), command);

    let plugin = PluginRow {
        id: PluginName::parse("p@m").unwrap(),
        version: Some("1.0".to_owned()),
        user: true,
        here: Some(InstallScope::Local),
        other: false,
    };
    let wire =
        json!({"id": "p@m", "version": "1.0", "user": true, "here": "local", "other": false});
    assert_eq!(to_value(&plugin).unwrap(), wire);
    assert_eq!(from_value::<PluginRow>(wire).unwrap(), plugin);

    let states = EffectiveStates {
        plugins: [(
            PluginName::parse("p@m").unwrap(),
            Effective {
                state: PluginState::On,
                from: StateFrom::Settings,
            },
        )]
        .into(),
        skills: [(
            SkillName::parse("s").unwrap(),
            Effective {
                state: SkillState::NameOnly,
                from: StateFrom::Project,
            },
        )]
        .into(),
    };
    let wire = json!({
        "plugins": {"p@m": {"state": "on", "from": "settings"}},
        "skills": {"s": {"state": "name-only", "from": "project"}},
    });
    assert_eq!(to_value(&states).unwrap(), wire);
    assert_eq!(from_value::<EffectiveStates>(wire).unwrap(), states);
    assert_eq!(
        to_value(ItemStates::default()).unwrap(),
        json!({"plugins": {}, "skills": {}})
    );
}

#[test]
fn pos_a_plugin_info_and_the_states_survive_the_wire() {
    let info = PluginInfo {
        id: PluginName::parse("p@m").unwrap(),
        installed: PluginRow {
            id: PluginName::parse("p@m").unwrap(),
            version: None,
            user: true,
            here: None,
            other: false,
        },
        manifest: true,
        name: "p".to_owned(),
        version: Some("1".to_owned()),
        description: None,
        author: None,
        components: Components {
            skills: 1,
            commands: 2,
            agents: 3,
            hooks: true,
            mcp: false,
            lsp: true,
        },
        options: vec![PluginOption {
            key: "k".to_owned(),
            kind: OptionKind::Directory,
            title: None,
            description: None,
            required: true,
            default: Some("d".to_owned()),
            choices: vec!["a".to_owned()],
        }],
        options_sensitive: 4,
        options_more: 5,
    };
    let wire = json!({
        "id": "p@m",
        "installed": {"id": "p@m", "version": null, "user": true, "here": null, "other": false},
        "manifest": true, "name": "p", "version": "1", "description": null, "author": null,
        "components": {"skills": 1, "commands": 2, "agents": 3,
            "hooks": true, "mcp": false, "lsp": true},
        "options": [{"key": "k", "kind": "directory", "title": null, "description": null,
            "required": true, "default": "d", "choices": ["a"]}],
        "options_sensitive": 4, "options_more": 5,
    });
    assert_eq!(to_value(&info).unwrap(), wire);
    assert_eq!(from_value::<PluginInfo>(wire).unwrap(), info);
}

#[test]
fn pos_the_states_view_and_the_option_kinds_survive_the_wire() {
    for (kind, word) in [
        (OptionKind::String, "string"),
        (OptionKind::Number, "number"),
        (OptionKind::Boolean, "boolean"),
        (OptionKind::File, "file"),
    ] {
        assert_eq!(to_value(kind).unwrap(), json!(word));
    }

    let states = StatesView {
        settings: ItemStates::default(),
        own: None,
        effective: None,
    };
    let empty = json!({"plugins": {}, "skills": {}});
    let wire = json!({"settings": empty, "own": null, "effective": null});
    assert_eq!(to_value(&states).unwrap(), wire);
    assert_eq!(from_value::<StatesView>(wire).unwrap(), states);
}

#[test]
fn pos_a_skill_row_and_a_skill_info_survive_the_wire() {
    let row = SkillRow {
        name: "a".to_owned(),
        menu_name: Some("b".to_owned()),
        settable: true,
        sources: vec![SkillSource::User, SkillSource::Project],
        plugin: None,
        description: None,
        user_invocable: true,
        model_invocable: false,
    };
    let wire = json!({
        "name": "a", "menu_name": "b", "settable": true, "sources": ["user", "project"],
        "plugin": null, "description": null, "user_invocable": true, "model_invocable": false,
    });
    assert_eq!(to_value(&row).unwrap(), wire);
    assert_eq!(from_value::<SkillRow>(wire).unwrap(), row);

    let info = SkillInfo {
        name: "c".to_owned(),
        sources: vec![SkillSource::Plugin],
        plugin: Some(PluginName::parse("p@m").unwrap()),
        headers: vec![SkillHeader {
            source: SkillSource::Plugin,
            fields: [("name".to_owned(), "c".to_owned())].into(),
        }],
        body: None,
        editable: Some(false),
        reason: Some(SkillReason::Refused),
    };
    let wire = json!({
        "name": "c", "sources": ["plugin"], "plugin": "p@m",
        "headers": [{"source": "plugin", "fields": {"name": "c"}}],
        "body": null, "editable": false, "reason": "refused",
    });
    assert_eq!(to_value(&info).unwrap(), wire);
    assert_eq!(from_value::<SkillInfo>(wire).unwrap(), info);
}

#[test]
fn pos_the_skill_reasons_are_kebab_case() {
    for (reason, word) in [
        (SkillReason::Missing, "missing"),
        (SkillReason::MixedLineEnds, "mixed-line-ends"),
        (SkillReason::ControlCharacter, "control-character"),
        (SkillReason::NotUtf8, "not-utf8"),
        (SkillReason::TooLarge, "too-large"),
        (SkillReason::Refused, "refused"),
    ] {
        assert_eq!(to_value(reason).unwrap(), json!(word));
    }
}

#[test]
fn neg_another_word_is_no_skill_source_or_reason() {
    for word in [json!("User"), json!("builtin"), json!("")] {
        assert!(from_value::<SkillSource>(word).is_err());
    }
    for word in [json!("MixedLineEnds"), json!("not_utf8"), json!("")] {
        assert!(from_value::<SkillReason>(word).is_err());
    }
}

#[test]
fn neg_another_word_is_no_option_kind() {
    for word in ["\"String\"", "\"secret\"", "\"\""] {
        assert!(serde_json::from_str::<OptionKind>(word).is_err(), "{word}");
    }
}

#[test]
fn neg_a_debug_of_a_preview_holds_no_word_of_the_text() {
    let line = DiffLine {
        kind: DiffKind::Added,
        text: "private words".to_owned(),
        no_newline: true,
    };
    let preview = SkillPreview {
        file: ".claude/skills/demo/SKILL.md".to_owned(),
        diff: vec![DiffHunk {
            old_start: 1,
            new_start: 1,
            lines: vec![line],
        }],
        hash: "h".to_owned(),
        changed: true,
        more: 0,
    };

    let shown = format!("{preview:?}");

    assert!(shown.contains("Added"), "{shown}");
    assert!(!shown.contains("private"), "{shown}");
}

#[test]
fn neg_a_debug_of_a_skills_info_holds_no_word_of_the_text() {
    let info = SkillInfo {
        name: "demo".to_owned(),
        sources: Vec::new(),
        plugin: None,
        headers: Vec::new(),
        body: Some("private words".to_owned()),
        editable: Some(true),
        reason: None,
    };

    let shown = format!("{info:?}");

    assert!(shown.contains("demo"), "{shown}");
    assert!(!shown.contains("private"), "{shown}");
}

#[test]
fn neg_other_words_and_names_do_not_parse() {
    for word in [json!("Local"), json!("user"), json!("")] {
        assert!(from_value::<InstallScope>(word).is_err());
    }
    assert!(from_value::<StateFrom>(json!("Project")).is_err());
    assert!(from_value::<ItemStates>(json!({"plugins": {"a": "on"}, "skills": {}})).is_err());
}
