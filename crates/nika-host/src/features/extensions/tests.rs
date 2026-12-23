//! Tests of `plugins.list` and `plugins.info` over the real project list and settings, with the
//! real reader of a synthetic Claude folder or a fake one. Those of the skills' ops are in
//! `skills`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use nika_claude::dirs::ClaudeDir;
use nika_claude::plugins::ManifestRefusal;
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::{PluginName, ProjectKey};
use nika_kernel::ops::OpName;
use nika_kernel::proto::Request;
use nika_kernel::view::{PAGE_MAX, PluginInfo};
use nika_platform::user::current_owner;
use serde_json::{Map, Value, json};

use crate::features::extensions::api::register;
use crate::features::extensions::app::ExtensionsService;
use crate::features::extensions::domain::{Library, PluginError};
use crate::features::extensions::infra::claude::{ClaudeLibrary, word};
use crate::features::extensions::infra::fake::FakeLibrary;
use crate::features::extensions::infra::project_files::OsProjectFiles;
use crate::features::projects::{OsFolders, Projects, ProjectsSection};
use crate::features::settings::{SettingsSection, SettingsService};
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::ConfigDir;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, RequestCtx};

mod items;
mod skills;

const UNLISTED: &str = "0123456789abcdef";

pub(super) struct Setup {
    pub(super) dir: ConfigDir,
    pub(super) projects: Arc<Projects>,
    pub(super) settings: Arc<SettingsService>,
}

impl Setup {
    pub(super) fn new() -> Self {
        let dir = ConfigDir::new();
        let clock = Arc::new(FakeClock::new());
        let store = Arc::new(dir.store(
            vec![Arc::new(ProjectsSection), Arc::new(SettingsSection)],
            clock.clone(),
        ));
        let projects = Arc::new(Projects::new(
            Arc::clone(&store),
            Arc::new(OsFolders),
            clock,
            None,
        ));
        let settings = Arc::new(SettingsService::new(store));
        Self {
            dir,
            projects,
            settings,
        }
    }

    /// Lists a new project folder and gives its key and stored folder.
    pub(super) fn project(&self) -> (ProjectKey, PathBuf) {
        let folder = self.dir.tmp.path().join("demo");
        fs::create_dir(&folder).unwrap();
        let folder = folder.to_str().unwrap();
        let key = self.projects.add(folder).unwrap().project.key;
        let root = self.projects.root(&key).unwrap();
        (key, root)
    }

    /// Sets the items of the settings and those of the project of `key`.
    fn states(&self, key: &ProjectKey, settings: &Value, own: &Value) {
        let mut doc = self.dir.doc();
        doc["defaults"] = settings.clone();
        doc["perProject"] = json!({key.as_str(): own});
        self.dir.write_config(doc.to_string().as_bytes());
    }

    pub(super) fn claude(&self) -> PathBuf {
        self.dir.tmp.path().join("claude")
    }

    /// Writes `plugins/installed_plugins.json` of the synthetic Claude folder.
    fn installed(&self, plugins: &Value) {
        let folder = self.claude().join("plugins");
        fs::create_dir_all(&folder).unwrap();
        let text = json!({"plugins": plugins}).to_string();
        fs::write(folder.join("installed_plugins.json"), text).unwrap();
    }

    /// Lists `id` as installed for the user and writes its manifest.
    pub(super) fn plugin(&self, id: &str, manifest: &str) -> PathBuf {
        let folder = self.claude().join("plugins/cache/m/p");
        fs::create_dir_all(folder.join(".claude-plugin")).unwrap();
        fs::write(folder.join(".claude-plugin/plugin.json"), manifest).unwrap();
        self.installed(&json!({id: [{"scope": "user", "installPath": folder}]}));
        folder
    }

    fn table_of(&self, library: Arc<dyn Library>) -> OpTable {
        let files = OsProjectFiles::new(
            self.dir.paths.clone(),
            current_owner().unwrap(),
            Arc::new(FakeClock::new()),
        );
        let service = ExtensionsService::new(
            library,
            Arc::clone(&self.projects),
            Arc::clone(&self.settings),
            Arc::new(files),
        );
        register(OpTable::new(), &Arc::new(service))
    }

    fn real_table(&self) -> OpTable {
        let claude = ClaudeDir::at(self.claude());
        let owner = current_owner().unwrap();
        self.table_of(Arc::new(ClaudeLibrary::new(claude, owner)))
    }
}

/// Runs `op` with `args` as the pipeline does, keeping the whole error.
pub(super) fn call(table: &OpTable, op: OpName, args: Value) -> Result<Value, ErrorBody> {
    let entry = table.get(op).unwrap();
    (entry.check)(&args)?;
    let mut ctx = RequestCtx::new(ConnInfo::test());
    ctx.req = Some(Request {
        v: 1,
        id: 1,
        op: op.as_str().to_owned(),
        args,
    });
    (entry.run)(&ctx)
}

pub(super) fn error(code: ErrorCode, reason: Option<&str>, detail: Option<Value>) -> ErrorBody {
    ErrorBody {
        code,
        reason: reason.map(str::to_owned),
        detail,
    }
}

fn not_found() -> ErrorBody {
    error(ErrorCode::NotFound, None, None)
}

#[test]
fn pos_the_list_holds_states_of_both_levels() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    setup.states(
        &key,
        &json!({"plugins": {"a@m": "on", "b@m": "off"}, "skills": {"one": "off"}}),
        &json!({"plugins": {"b@m": "on"}, "skills": {"two": "name-only"}}),
    );
    setup.installed(&json!({
        "a@m": [{"scope": "user", "version": "1"}],
        "b@m": [{"scope": "local", "projectPath": root}],
    }));
    let table = setup.real_table();

    let answer = call(&table, OpName::PluginsList, json!({"project": key})).unwrap();

    let settings = json!({"plugins": {"a@m": "on", "b@m": "off"}, "skills": {"one": "off"}});
    let expected = json!({
        "plugins": [
            {"id": "a@m", "version": "1", "user": true, "here": null, "other": false},
            {"id": "b@m", "version": null, "user": false, "here": "local", "other": false},
        ],
        "states": {
            "settings": settings,
            "own": {"plugins": {"b@m": "on"}, "skills": {"two": "name-only"}},
            "effective": {
                "plugins": {
                    "a@m": {"state": "on", "from": "settings"},
                    "b@m": {"state": "on", "from": "project"},
                },
                "skills": {
                    "one": {"state": "off", "from": "settings"},
                    "two": {"state": "name-only", "from": "project"},
                },
            },
        },
    });
    assert_eq!(answer, expected);

    let answer = call(&table, OpName::PluginsList, json!({})).unwrap();
    assert_eq!(
        answer["states"],
        json!({"settings": settings, "own": null, "effective": null})
    );
    assert_eq!(answer["plugins"][1]["here"], json!(null));
}

#[test]
fn pos_the_info_is_that_of_the_installed_plugin_and_holds_no_path() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    let folder = setup.plugin("p@m", r#"{"name": "Demo"}"#);
    let table = setup.real_table();

    let answer = call(
        &table,
        OpName::PluginsInfo,
        json!({"name": "p@m", "project": key}),
    )
    .unwrap();

    let info: PluginInfo = serde_json::from_value(answer.clone()).unwrap();
    assert_eq!((info.name.as_str(), info.installed.user), ("Demo", true));
    let text = answer.to_string();
    for path in [root, folder, setup.dir.tmp.path().to_path_buf()] {
        // As it is, and as JSON writes it (Windows: the backslashes doubled).
        let path = path.to_str().unwrap();
        let written = serde_json::to_string(path).unwrap();
        assert!(!text.contains(path), "{text}");
        assert!(!text.contains(written.trim_matches('"')), "{text}");
    }
}

#[test]
fn neg_names_and_projects_are_checked() {
    let setup = Setup::new();
    setup.plugin("p@m", "{}");
    let table = setup.real_table();
    let bad_name = error(
        ErrorCode::Invalid,
        None,
        Some(json!({"field": "name", "why": "must be <plugin>@<marketplace>"})),
    );

    for name in [json!("a"), json!("../x@m"), json!(""), json!(5)] {
        let answer = call(&table, OpName::PluginsInfo, json!({"name": name}));
        assert_eq!(answer, Err(bad_name.clone()), "{name}");
    }
    for (op, args) in [
        (OpName::PluginsList, json!({"project": UNLISTED})),
        (
            OpName::PluginsInfo,
            json!({"name": "p@m", "project": UNLISTED}),
        ),
        (OpName::PluginsInfo, json!({"name": "other@m"})),
    ] {
        assert_eq!(call(&table, op, args.clone()), Err(not_found()), "{args}");
    }
    for (op, args) in [
        (OpName::PluginsList, json!([])),
        (OpName::PluginsList, json!({"project": "../x"})),
        (OpName::PluginsList, json!({"path": "x"})),
        (OpName::PluginsInfo, json!({})),
        (OpName::PluginsInfo, json!({"name": "p@m", "path": "x"})),
    ] {
        let answer = call(&table, op, args.clone()).map_err(|e| e.code);
        assert_eq!(answer, Err(ErrorCode::Invalid), "{args}");
    }
}

#[test]
fn neg_a_plugin_with_no_folder_in_the_cache_is_not_found() {
    let setup = Setup::new();
    setup.installed(&json!({"p@m": [{"scope": "user"}]}));

    let answer = call(
        &setup.real_table(),
        OpName::PluginsInfo,
        json!({"name": "p@m"}),
    );

    assert_eq!(answer, Err(not_found()));
}

#[test]
fn neg_a_refused_manifest_is_a_conflict_with_its_word() {
    let setup = Setup::new();
    let refused = |why: &str| {
        error(
            ErrorCode::Conflict,
            Some("file-refused"),
            Some(json!({"why": why})),
        )
    };
    setup.plugin("p@m", "[]");

    let answer = call(
        &setup.real_table(),
        OpName::PluginsInfo,
        json!({"name": "p@m"}),
    );
    assert_eq!(answer, Err(refused("not-a-manifest")));

    for (why, word_of) in [
        (ManifestRefusal::Link, "link"),
        (ManifestRefusal::NotAFolder, "not-a-folder"),
        (ManifestRefusal::NotRegular, "not-regular"),
        (ManifestRefusal::ForeignOwner, "foreign-owner"),
        (ManifestRefusal::TooLarge, "too-large"),
        (ManifestRefusal::NotAManifest, "not-a-manifest"),
        (ManifestRefusal::Unreadable, "unreadable"),
    ] {
        assert_eq!(word(why), word_of);
        let library = FakeLibrary::new(Err(PluginError::Refused(word(why))));
        let table = setup.table_of(Arc::new(library));
        let answer = call(&table, OpName::PluginsInfo, json!({"name": "p@m"}));
        assert_eq!(answer, Err(refused(word_of)));
    }
}

#[test]
fn pos_the_reader_is_asked_for_the_name_in_the_projects_folder() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    let library = Arc::new(FakeLibrary::new(Err(PluginError::NotFound)));
    let table = setup.table_of(library.clone());

    let answer = call(
        &table,
        OpName::PluginsInfo,
        json!({"name": "p@m", "project": key}),
    );

    assert_eq!(answer, Err(not_found()));
    let asked = (Some(PluginName::parse("p@m").unwrap()), Some(root));
    assert_eq!(library.asked(), [asked]);
}

#[test]
fn neg_an_unlisted_project_never_reaches_the_reader() {
    let setup = Setup::new();
    let library = Arc::new(FakeLibrary::new(Err(PluginError::NotFound)));
    let table = setup.table_of(library.clone());

    let answer = call(&table, OpName::PluginsList, json!({"project": UNLISTED}));

    assert_eq!(answer, Err(not_found()));
    assert_eq!(library.asked(), []);
}

/// 200 names of the longest plugin, each starting with `first`.
fn longest_plugins(first: char) -> Vec<String> {
    (0..200)
        .map(|n| format!("{first}{n:0>99}@{}", "m".repeat(100)))
        .collect()
}

/// 200 entries of each kind, with the longest names and states.
fn longest_states(first: char) -> Value {
    let plugins: Map<String, Value> = longest_plugins(first)
        .into_iter()
        .map(|name| (name, json!("off")))
        .collect();
    let skills: Map<String, Value> = (0..200)
        .map(|n| (format!("{first}{n:0>99}"), json!("user-invocable-only")))
        .collect();
    json!({"plugins": plugins, "skills": skills})
}

#[test]
fn pos_the_longest_list_fits_a_frame() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    setup.states(&key, &longest_states('s'), &longest_states('o'));
    let version = "\u{1f600}".repeat(40);
    let installed: Map<String, Value> = longest_plugins('s')
        .into_iter()
        .map(|id| {
            let record = json!({"scope": "local", "projectPath": root, "version": version});
            (id, json!([record]))
        })
        .collect();
    setup.installed(&Value::Object(installed));

    let answer = call(
        &setup.real_table(),
        OpName::PluginsList,
        json!({"project": key}),
    )
    .unwrap();

    assert_eq!(answer["plugins"].as_array().unwrap().len(), 200);
    let effective = &answer["states"]["effective"];
    for kind in ["plugins", "skills"] {
        assert_eq!(effective[kind].as_object().unwrap().len(), 400, "{kind}");
    }
    let size = serde_json::to_vec(&answer).unwrap().len();
    assert!(size <= PAGE_MAX, "{size}");
}
