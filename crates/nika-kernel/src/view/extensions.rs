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
    fn neg_other_words_and_names_do_not_parse() {
        for word in [json!("Local"), json!("user"), json!("")] {
            assert!(from_value::<InstallScope>(word).is_err());
        }
        assert!(from_value::<StateFrom>(json!("Project")).is_err());
        assert!(from_value::<ItemStates>(json!({"plugins": {"a": "on"}, "skills": {}})).is_err());
    }
}
