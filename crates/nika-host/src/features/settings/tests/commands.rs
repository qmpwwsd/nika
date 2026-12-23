//! Tests of `commands.list` over the real project list and settings, with a source that records
//! what it was asked.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use nika_claude::dirs::ClaudeDir;
use nika_kernel::error::ErrorCode;
use nika_kernel::ids::{PluginName, ProjectKey};
use nika_kernel::ops::OpName;
use nika_kernel::view::{CommandRow, ItemStates, PAGE_MAX};
use nika_platform::user::current_owner;
use serde_json::{Value, json};

use crate::features::projects::{OsFolders, Projects, ProjectsSection};
use crate::features::settings::api::register_commands;
use crate::features::settings::app::{CommandsService, SettingsService};
use crate::features::settings::domain::commands::CommandSource;
use crate::features::settings::infra::commands::ClaudeCommands;
use crate::features::settings::infra::section::SettingsSection;
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::{ConfigDir, run};
use crate::shared::optable::OpTable;

/// What the source was asked: the project's folder and the plugins switched on.
type Asked = (Option<PathBuf>, Vec<PluginName>);

#[derive(Default)]
struct Recording(Mutex<Vec<Asked>>);

impl CommandSource for Recording {
    fn list(&self, root: Option<&Path>, applied: &[PluginName]) -> Vec<CommandRow> {
        let asked = (root.map(Path::to_path_buf), applied.to_vec());
        self.0.lock().unwrap().push(asked);
        vec![CommandRow {
            name: "one".to_owned(),
            description: None,
            argument_hint: None,
            source: "user".to_owned(),
            dialog: false,
        }]
    }
}

/// A source that gives the same rows to every request.
struct Fixed(Vec<CommandRow>);

impl CommandSource for Fixed {
    fn list(&self, _: Option<&Path>, _: &[PluginName]) -> Vec<CommandRow> {
        self.0.clone()
    }
}

/// 1,000 rows in the order they are shown, 300 of the project, the user and Claude first, then
/// those of a plugin. Both texts of each row are `text`.
fn rows(text: &str) -> Vec<CommandRow> {
    (0..1_000)
        .map(|n| {
            let source = ["project", "user", "builtin", "p"][(n / 100).min(3)];
            CommandRow {
                name: format!("{source}:{n:0>90}"),
                description: Some(text.to_owned()),
                argument_hint: Some(text.to_owned()),
                source: source.to_owned(),
                dialog: false,
            }
        })
        .collect()
}

struct Setup {
    dir: ConfigDir,
    source: Arc<Recording>,
    projects: Arc<Projects>,
    settings: Arc<SettingsService>,
    table: OpTable,
}

impl Setup {
    fn new() -> Self {
        let dir = ConfigDir::new();
        let clock = Arc::new(FakeClock::new());
        let store = Arc::new(dir.store(
            vec![Arc::new(ProjectsSection), Arc::new(SettingsSection)],
            clock.clone(),
        ));
        let projects = Arc::new(Projects::new(
            Arc::clone(&store),
            Arc::new(OsFolders),
            clock.clone(),
            None,
        ));
        let settings = Arc::new(SettingsService::new(store));
        let source = Arc::new(Recording::default());
        let commands =
            CommandsService::new(source.clone(), Arc::clone(&projects), Arc::clone(&settings));
        let table = register_commands(OpTable::new(), &Arc::new(commands));
        Self {
            dir,
            source,
            projects,
            settings,
            table,
        }
    }

    /// Lists a new project folder and gives its key and stored folder.
    fn project(&self) -> (ProjectKey, PathBuf) {
        let folder = self.dir.tmp.path().join("demo");
        fs::create_dir(&folder).unwrap();
        let key = self
            .projects
            .add(folder.to_str().unwrap())
            .unwrap()
            .project
            .key;
        let root = self.projects.root(&key).unwrap();
        (key, root)
    }

    /// Sets the plugins of the settings and those of the project of `key`.
    fn plugins(&self, key: &ProjectKey, settings: &Value, own: &Value) {
        let mut doc = self.dir.doc();
        doc["defaults"] = json!({"plugins": settings});
        doc["perProject"] = json!({key.as_str(): {"plugins": own}});
        self.dir.write_config(doc.to_string().as_bytes());
    }

    fn list(&self, args: Value) -> Result<Value, ErrorCode> {
        run(&self.table, OpName::CommandsList, args)
    }

    /// `commands.list` over the folders of `claude` and of the listed projects.
    fn real_table(&self, claude: &Path) -> OpTable {
        let owner = current_owner().unwrap();
        let clock = Arc::new(FakeClock::new());
        let claude = ClaudeDir::at(claude.to_path_buf());
        self.table_of(Arc::new(ClaudeCommands::new(claude, owner, clock)))
    }

    /// `commands.list` over `source`.
    fn table_of(&self, source: Arc<dyn CommandSource>) -> OpTable {
        let commands = CommandsService::new(
            source,
            Arc::clone(&self.projects),
            Arc::clone(&self.settings),
        );
        register_commands(OpTable::new(), &Arc::new(commands))
    }

    fn asked(&self) -> Vec<Asked> {
        self.source.0.lock().unwrap().clone()
    }
}

fn names(names: &[&str]) -> Vec<PluginName> {
    names
        .iter()
        .map(|name| PluginName::parse(name).unwrap())
        .collect()
}

#[test]
fn pos_commands_list_gives_the_rows_for_the_plugins_on_for_the_project() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    setup.plugins(
        &key,
        &json!({"a@m": "on", "b@m": "on", "c@m": "off"}),
        &json!({"b@m": "off", "d@m": "on"}),
    );

    let answer = setup.list(json!({"project": key})).unwrap();

    assert_eq!(
        answer,
        json!({"commands": [{
            "name": "one", "description": null, "argument_hint": null,
            "source": "user", "dialog": false,
        }]})
    );
    assert_eq!(setup.asked(), vec![(Some(root), names(&["a@m", "d@m"]))]);
}

#[test]
fn pos_commands_list_answers_no_path() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    let claude = setup.dir.tmp.path().join("claude");
    for (folder, name) in [(claude.clone(), "mine"), (root.join(".claude"), "theirs")] {
        let commands = folder.join("commands");
        fs::create_dir_all(&commands).unwrap();
        fs::write(commands.join(format!("{name}.md")), "text").unwrap();
    }
    let table = setup.real_table(&claude);

    let answer = run(&table, OpName::CommandsList, json!({"project": key})).unwrap();

    let text = answer.to_string();
    assert!(text.contains(r#""mine""#), "{text}");
    assert!(text.contains(r#""theirs""#), "{text}");
    for path in [root, claude, setup.dir.tmp.path().to_path_buf()] {
        // As it is, and as JSON writes it (Windows: the backslashes doubled).
        let path = path.to_str().unwrap();
        let written = serde_json::to_string(path).unwrap();
        assert!(!text.contains(path), "{text}");
        assert!(!text.contains(written.trim_matches('"')), "{text}");
    }
}

#[test]
fn pos_the_items_of_a_project_and_of_the_settings_are_what_the_file_holds() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    setup.plugins(&key, &json!({"a@m": "on"}), &json!({"b@m": "off"}));

    let own = setup.projects.items(&key).unwrap();
    let settings = setup.settings.items();

    assert_eq!(
        serde_json::to_value(own).unwrap(),
        json!({"plugins": {"b@m": "off"}, "skills": {}})
    );
    assert_eq!(
        serde_json::to_value(settings).unwrap(),
        json!({"plugins": {"a@m": "on"}, "skills": {}})
    );
}

#[test]
fn neg_the_items_of_an_unlisted_key_are_none_and_of_no_file_empty() {
    let setup = Setup::new();
    let unlisted = ProjectKey::parse("0123456789abcdef").unwrap();

    assert_eq!(setup.projects.items(&unlisted), None);
    assert_eq!(setup.settings.items(), ItemStates::default());
}

/// The rows `commands.list` answers for a source of `given`, after checking that the answer
/// fits one frame, that they are the first of `given` and that one more would not have fitted.
fn answered(given: &[CommandRow]) -> usize {
    let setup = Setup::new();
    let table = setup.table_of(Arc::new(Fixed(given.to_vec())));

    let answer = run(&table, OpName::CommandsList, json!({})).unwrap();

    let size = answer.to_string().len();
    assert!(size <= PAGE_MAX, "{size}");
    let kept = answer["commands"].as_array().unwrap().len();
    assert_eq!(answer, json!({"commands": &given[..kept]}));
    if let Some(next) = given.get(kept) {
        let more = size + 1 + serde_json::to_string(next).unwrap().len();
        assert!(more > PAGE_MAX, "{more}");
    }
    kept
}

#[test]
fn neg_an_answer_of_the_longest_texts_is_cut_to_one_frame() {
    for text in ["\u{1d11e}".repeat(200), "\"\\".repeat(100)] {
        let given = rows(&text);

        let kept = answered(&given);

        assert!((300..1_000).contains(&kept), "{kept}");
    }
}

#[test]
fn pos_an_answer_that_fits_keeps_every_row() {
    assert_eq!(answered(&rows("short")), 1_000);
}

#[test]
fn pos_commands_list_without_a_project_asks_for_none() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    setup.plugins(&key, &json!({"a@m": "on"}), &json!({}));

    setup.list(json!({})).unwrap();

    assert_eq!(setup.asked(), vec![(None, names(&["a@m"]))]);
}

#[test]
fn pos_commands_list_of_a_moved_project_has_no_project_folder() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    fs::remove_dir(&root).unwrap();

    setup.list(json!({"project": key})).unwrap();

    assert_eq!(setup.asked(), vec![(None, names(&[]))]);
}

#[test]
fn neg_commands_list_of_an_unlisted_project_is_not_found() {
    let setup = Setup::new();
    setup.project();

    let answer = setup.list(json!({"project": "0123456789abcdef"}));

    assert_eq!(answer, Err(ErrorCode::NotFound));
    assert_eq!(setup.asked(), []);
}

#[test]
fn neg_commands_list_takes_only_a_project_key() {
    let setup = Setup::new();
    for args in [
        json!({"project": "../x"}),
        json!({"project": 3}),
        json!({"path": "/x"}),
        json!([]),
    ] {
        assert_eq!(setup.list(args.clone()), Err(ErrorCode::Invalid), "{args}");
    }
    assert_eq!(setup.asked(), []);
}
