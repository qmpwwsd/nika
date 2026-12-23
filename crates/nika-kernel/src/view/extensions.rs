//! The shapes of commands, plugins and skills, and of what is switched on.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{PluginName, PluginState, SkillName, SkillState};

/// A slash command or skill the user can type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRow {
    /// The name without the `/`; a plugin's is `<plugin>:<name>`.
    pub name: String,
    /// What it does.
    pub description: Option<String>,
    /// The arguments it takes.
    pub argument_hint: Option<String>,
    /// `builtin`, `user`, `project` or the plugin's name.
    pub source: String,
    /// It opens a dialog or picker of Claude's.
    pub dialog: bool,
}

/// An installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRow {
    /// `<plugin>@<marketplace>`.
    pub id: PluginName,
    /// Its version.
    pub version: Option<String>,
    /// It is installed for every project.
    pub user: bool,
    /// How it is installed for the project asked about.
    pub here: Option<InstallScope>,
    /// It is installed for another folder.
    pub other: bool,
}

/// How a plugin is installed for one folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallScope {
    /// For this user only.
    Local,
    /// For everyone who works in the folder.
    Project,
}

/// The states set for plugins and skills, at one level; a name that is absent is not set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemStates {
    /// The plugins.
    pub plugins: BTreeMap<PluginName, PluginState>,
    /// The skills.
    pub skills: BTreeMap<SkillName, SkillState>,
}

/// Where an effective state comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StateFrom {
    /// The global settings.
    Settings,
    /// The project's own config.
    Project,
}

/// The state that holds for one item, and where it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effective<S> {
    /// The state.
    pub state: S,
    /// The level that set it.
    pub from: StateFrom,
}

/// The states that hold in one project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveStates {
    /// The plugins.
    pub plugins: BTreeMap<PluginName, Effective<PluginState>>,
    /// The skills.
    pub skills: BTreeMap<SkillName, Effective<SkillState>>,
}

/// The states set for plugins and skills, as the list of plugins shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatesView {
    /// Those of the settings, for every project.
    pub settings: ItemStates,
    /// The project's own; `None` without a project.
    pub own: Option<ItemStates>,
    /// What holds in the project; `None` without one.
    pub effective: Option<EffectiveStates>,
}

/// What nika shows of one installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginInfo {
    /// `<plugin>@<marketplace>`.
    pub id: PluginName,
    /// How it is installed.
    pub installed: PluginRow,
    /// It has a manifest, `.claude-plugin/plugin.json`.
    pub manifest: bool,
    /// The manifest's name, else the plugin part of the id.
    pub name: String,
    /// The manifest's version.
    pub version: Option<String>,
    /// What it does.
    pub description: Option<String>,
    /// Who wrote it.
    pub author: Option<String>,
    /// What it brings.
    pub components: Components,
    /// The options it asks for, those that are not secret.
    pub options: Vec<PluginOption>,
    /// How many secret options it has; nothing else of them is kept.
    pub options_sensitive: u32,
    /// The options after the first 50, which are not looked at.
    pub options_more: u32,
}

/// What a plugin brings. Each count stops at 200.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Components {
    /// Its skills.
    pub skills: u32,
    /// Its commands.
    pub commands: u32,
    /// Its agents.
    pub agents: u32,
    /// It has hooks.
    pub hooks: bool,
    /// It has MCP servers.
    pub mcp: bool,
    /// It has LSP servers.
    pub lsp: bool,
}

/// An option a plugin asks the user for. The stored value is never read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginOption {
    /// Its key.
    pub key: String,
    /// What it takes.
    pub kind: OptionKind,
    /// Its title.
    pub title: Option<String>,
    /// What it is for.
    pub description: Option<String>,
    /// It must be given.
    pub required: bool,
    /// The value it has when none is given, as text.
    pub default: Option<String>,
    /// The values it may take, at most 20.
    pub choices: Vec<String>,
}

/// What an option takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    /// A text.
    String,
    /// A number.
    Number,
    /// Yes or no.
    Boolean,
    /// A folder.
    Directory,
    /// A file.
    File,
}

#[cfg(test)]
mod tests {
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
    fn neg_another_word_is_no_option_kind() {
        for word in ["\"String\"", "\"secret\"", "\"\""] {
            assert!(serde_json::from_str::<OptionKind>(word).is_err(), "{word}");
        }
    }

    #[test]
    fn neg_other_words_and_names_do_not_parse() {
        for word in [json!("Local"), json!("user"), json!("")] {
            assert!(from_value::<InstallScope>(word).is_err());
        }
        assert!(from_value::<StateFrom>(json!("Project")).is_err());
        assert!(from_value::<ItemStates>(json!({"plugins": {"a": "on"}, "skills": {}})).is_err());
    }
}
