//! The store the host starts with, over the real sections: a `config.json` as 0.x wrote it is
//! carried over once, and only by the host that won its claim.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use nika_kernel::ops::OpName;
use nika_platform::private_fs::ensure_private_dir;
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::{Value, json};

use super::super::tests::{
    FakeHardening, log_events, names_in, no_other_host, started_line, temp_config, temp_paths,
};
use super::super::*;
use super::*;
use crate::shared::clock::FakeClock;
use crate::shared::config_doc::{FileState, MIGRATION_NOTICE};
use crate::shared::demo_project;

/// A `config.json` as 0.x wrote it: every default spelled out, `fit` and `panePlacement` at the
/// top and `panePlacement` in the project's own config.
fn old_config() -> Value {
    let key = demo_project::key();
    json!({
        "models": {
            "orchestrator": "claude-fable-5-1",
            "reasoner": "claude-opus-5-5",
            "builder": "claude-sonnet-5-5",
            "scout": "claude-haiku-5-5",
        },
        "remoteControl": {"enabled": false, "prefix": ""},
        "permissionMode": "default",
        "panePlacement": "beside",
        "limits": {"maxAgents": 3},
        "defaults": {"plugins": {}, "skills": {}},
        "perProject": {key.as_str(): {
            "models": {"builder": "claude-sonnet-5-5"},
            "permissionMode": "plan",
            "panePlacement": "under-last",
            "maxAgents": 2,
        }},
        "projects": [{
            "key": key.as_str(),
            "dir": demo_project::DIR,
            "name": "demo",
            "addedAt": "2026-01-01T00:00:00.000Z",
        }],
        "rules": {"localTemplate": null},
        "ui": {"theme": "system", "singleKeyShortcuts": true, "sidebar": "full"},
        "compaction": {"enabled": true, "pct": 80, "window": 400_000},
        "attachments": {"keepDays": 7},
        "fit": {"mode": "auto"},
    })
}

/// The bytes 0.x wrote for `config`.
fn written_by_0x(config: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(config).unwrap();
    bytes.push(b'\n');
    bytes
}

struct Setup {
    _tmp: TempDir,
    paths: Paths,
}

impl Setup {
    /// A config folder that holds `config` as 0.x left it.
    fn new(config: &Value) -> Self {
        let tmp = TempDir::new().unwrap();
        let paths = temp_paths(&tmp);
        put(&paths, config);
        Self { _tmp: tmp, paths }
    }

    fn store(&self) -> ConfigStore {
        store(
            &self.paths,
            current_owner().unwrap(),
            Arc::new(FakeClock::new()),
            Arc::new(|_, _| {}),
        )
    }

    fn text(&self) -> String {
        fs::read_to_string(self.paths.config_file()).unwrap()
    }

    fn value(&self) -> Value {
        serde_json::from_str(&self.text()).unwrap()
    }
}

fn put(paths: &Paths, config: &Value) {
    ensure_private_dir(&paths.config, &current_owner().unwrap()).unwrap();
    fs::write(paths.config_file(), written_by_0x(config)).unwrap();
}

/// What a load that migrated left out.
fn dropped_by(state: FileState) -> Vec<&'static str> {
    match state {
        FileState::Migrated { dropped } => dropped,
        other => panic!("not migrated: {other:?}"),
    }
}

/// The backup folders of the migrations of `paths`: everything there but the notice.
fn sets_of(paths: &Paths) -> Vec<String> {
    let mut names = names_in(&paths.migration_dir());
    names.retain(|name| name != "notice.json");
    names
}

/// The copy the one migration of `paths` made.
fn copy_of(paths: &Paths) -> PathBuf {
    let sets = sets_of(paths);
    assert_eq!(sets.len(), 1, "{sets:?}");
    paths.migration_dir().join(&sets[0]).join("config.json")
}

#[test]
fn pos_migration_keeps_a_byte_copy_drops_fit_and_placement_with_one_notice() {
    let s = Setup::new(&old_config());
    let before = fs::read(s.paths.config_file()).unwrap();
    let store = s.store();

    let l = store.load();

    assert_eq!(l.warnings, Vec::<String>::new());
    assert_eq!(dropped_by(l.state), ["fit", "panePlacement"]);
    let copy = copy_of(&s.paths);
    assert_eq!(fs::read(&copy).unwrap(), before);
    assert_eq!(store.notices(), [MIGRATION_NOTICE]);
    let v2 = s.value();
    assert_eq!(v2["version"], json!(2));
    assert!(!s.text().contains("panePlacement") && !s.text().contains("\"fit\""));
    let own = &v2["perProject"][demo_project::key().as_str()];
    assert_eq!(own["permissionMode"], json!("plan"));
    assert_eq!(own["models"], json!({"builder": "claude-sonnet-5-5"}));
    assert_eq!(own["maxAgents"], json!(2));
    assert_eq!(v2["projects"], old_config()["projects"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(&copy), 0o600);
        assert_eq!(mode(copy.parent().unwrap()), 0o700);
        assert_eq!(mode(&s.paths.migration_dir()), 0o700);
    }
}

#[test]
fn pos_migration_keeps_max_agents_as_saved() {
    let s = Setup::new(&old_config());
    s.store().load();
    assert_eq!(s.value()["version"], json!(2));
    assert_eq!(s.value()["limits"]["maxAgents"], json!(3));
}

#[test]
fn pos_migration_carries_over_the_values_that_are_not_the_defaults() {
    let mut config = old_config();
    let groups = json!({
        "models": {
            "orchestrator": "opus", "reasoner": "sonnet",
            "builder": "haiku", "scout": "claude-fable-5-1[1m]",
        },
        "remoteControl": {"enabled": true, "prefix": "demo"},
        "rules": {"localTemplate": "my_rules-2.md"},
        "ui": {"theme": "dark", "singleKeyShortcuts": false, "sidebar": "rail"},
        "compaction": {"enabled": false, "pct": 55, "window": "model"},
    });
    for (key, value) in groups.as_object().unwrap() {
        config[key] = value.clone();
    }
    let s = Setup::new(&config);

    let l = s.store().load();

    assert_eq!(l.warnings, Vec::<String>::new());
    let v2 = s.value();
    // Version 2 also has keys that no 0.x file had: each group is the defaults under what the
    // file carried, so a key that only the migration adds is noticed.
    let defaults = default_settings();
    for (key, value) in groups.as_object().unwrap() {
        let mut want = defaults[key].clone();
        for (inner, carried) in value.as_object().unwrap() {
            want[inner] = carried.clone();
        }
        assert_eq!(v2[key], want, "{key}");
    }
}

/// The settings of a host that finds no `config.json`.
fn default_settings() -> Value {
    let tmp = TempDir::new().unwrap();
    let paths = temp_paths(&tmp);
    let log = Arc::new(HostLog::open(&paths).unwrap());
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new());
    let (_, settings) = config_features(&paths, current_owner().unwrap(), clock, &log);
    serde_json::to_value(settings.get().settings).unwrap()
}

#[test]
fn pos_the_settings_and_the_projects_of_a_host_share_the_store_that_migrated() {
    let s = Setup::new(&old_config());
    let log = Arc::new(HostLog::open(&s.paths).unwrap());
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new());

    let (projects, settings) = config_features(&s.paths, current_owner().unwrap(), clock, &log);

    // Only the store that read the 0.x file knows that it was one.
    let view = settings.get();
    assert_eq!(view.notices, [MIGRATION_NOTICE]);
    assert_eq!(view.settings.limits.max_agents, 3);
    assert_eq!(projects.list().projects.len(), 1);
    let ops = op_table(
        &Arc::new(Sessions::new()),
        PROTO,
        Extras {
            projects: Some(&projects),
            settings: Some(&settings),
            ..Extras::default()
        },
    );
    for op in [
        OpName::ProjectsList,
        OpName::ProjectsSettingsGet,
        OpName::ProjectsSettingsSet,
        OpName::SettingsGet,
        OpName::SettingsSet,
    ] {
        assert!(ops.get(op).is_some(), "{}", op.as_str());
    }
}

#[test]
fn neg_a_table_with_no_extras_has_no_settings_ops() {
    let ops = op_table(&Arc::new(Sessions::new()), PROTO, Extras::default());

    for op in [OpName::SettingsGet, OpName::SettingsSet] {
        assert!(ops.get(op).is_none(), "{}", op.as_str());
    }
}

#[test]
fn neg_a_second_start_migrates_nothing() {
    let s = Setup::new(&old_config());
    s.store().load();
    let after = fs::read(s.paths.config_file()).unwrap();

    let again = s.store();
    let l = again.load();

    assert_eq!(l.state, FileState::Read);
    // Nothing is migrated, and the first migration is still to be shown.
    assert_eq!(again.notices(), [MIGRATION_NOTICE]);
    assert_eq!(fs::read(s.paths.config_file()).unwrap(), after);
    assert_eq!(sets_of(&s.paths).len(), 1);
}

#[test]
fn neg_a_later_host_does_not_log_the_warnings_of_the_notice() {
    // A lossy file: the migration has a warning to keep.
    let s = Setup::new(&json!({"limits": {"maxAgents": 99}}));
    let log = Arc::new(HostLog::open(&s.paths).unwrap());
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new());
    let owner = current_owner().unwrap();
    let count = || {
        let text = fs::read_to_string(s.paths.state.join("logs/host.log")).unwrap();
        text.matches("config_warnings").count()
    };
    let first = start(&s.paths, owner.clone(), Arc::clone(&clock), &log);
    assert_eq!(count(), 1);
    let second = start(&s.paths, owner, clock, &log);
    assert_eq!(second.load().warnings, first.load().warnings);
    assert_eq!(count(), 1);
}

#[test]
fn pos_legacy_shapes_migrate() {
    let key = demo_project::key();
    let key = key.as_str();
    // 0.3.3 kept lists in `plugins.perProject`, 0.3.4 kept a list in the project's own config.
    for config in [
        json!({"plugins": {"perProject": {key: ["a@b"]}}}),
        json!({"perProject": {key: {"plugins": ["a@b"]}}}),
    ] {
        let s = Setup::new(&config);
        let l = s.store().load();
        assert_eq!(l.warnings, Vec::<String>::new(), "{config}");
        assert!(dropped_by(l.state).is_empty(), "{config}");
        let v2 = s.value();
        assert_eq!(
            v2["perProject"][key]["plugins"],
            json!({"a@b": "on"}),
            "{config}"
        );
        assert_eq!(v2.get("plugins"), None, "{config}");
    }
}

#[test]
fn neg_a_0x_file_with_bad_values_migrates_with_warnings() {
    let mut config = old_config();
    config["compaction"]["pct"] = json!(19);
    config["limits"]["maxAgents"] = json!(9);
    let s = Setup::new(&config);
    let before = fs::read(s.paths.config_file()).unwrap();

    let l = s.store().load();

    assert_eq!(
        l.warnings,
        [
            "limits.maxAgents: must be an integer from 1 to 8; default used",
            "compaction.pct: must be an integer from 20 to 95; default used",
        ]
    );
    dropped_by(l.state);
    assert_eq!(fs::read(copy_of(&s.paths)).unwrap(), before);
    let v2 = s.value();
    assert_eq!(v2["compaction"]["pct"], json!(80));
    assert_eq!(v2["limits"]["maxAgents"], json!(5));
}

#[test]
fn pos_a_0x_file_with_nothing_to_drop_gives_no_notice() {
    let s = Setup::new(&json!({"limits": {"maxAgents": 2}}));
    let store = s.store();
    assert_eq!(dropped_by(store.load().state), [] as [&str; 0]);
    assert_eq!(store.notices(), [] as [&str; 0]);
}

#[test]
fn pos_a_host_that_wins_its_claim_carries_the_0x_file_over_and_says_so() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    let mut old = old_config();
    old["limits"]["maxAgents"] = json!(9);
    put(&config.paths, &old);
    let hardening = FakeHardening::new(&config, Ok(()));

    let outcome = run_with(&config, &no_other_host(), &hardening);

    assert!(matches!(outcome, Ok(RunOutcome::Exited)), "{outcome:?}");
    let events = log_events(&config.paths);
    assert_eq!(events[0], started_line());
    assert_eq!(
        events[events.len() - 2..],
        [
            "config_migrated dropped=fit,panePlacement",
            "config_warnings count=1"
        ]
    );
    let text = fs::read_to_string(config.paths.config_file()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap()["version"],
        json!(2)
    );
}

#[test]
fn neg_a_host_that_loses_the_claim_leaves_the_0x_file_as_it_is() {
    let temp = TempDir::new().unwrap();
    let config = temp_config(&temp);
    put(&config.paths, &old_config());
    let before = fs::read(config.paths.config_file()).unwrap();
    let terms = Terms {
        proto: PROTO,
        check_every: config.inode_check_every,
        changes: Box::new(|_| {}),
    };
    let first = Instance::claim(
        &config.paths,
        &config.endpoint,
        &no_other_host(),
        Arc::new(|_| {}),
        terms,
    );
    let first = first.unwrap().expect("the first host takes the place");
    let hardening = FakeHardening::new(&config, Ok(()));

    let outcome = run_with(&config, &no_other_host(), &hardening);

    assert!(
        matches!(outcome, Ok(RunOutcome::AnotherHostRunning)),
        "{outcome:?}"
    );
    assert_eq!(fs::read(config.paths.config_file()).unwrap(), before);
    assert!(!config.paths.migration_dir().exists());
    assert_eq!(log_events(&config.paths), Vec::<String>::new());
    drop(first);
}
