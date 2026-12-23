//! What `item.set` writes and what it leaves alone, also when the file or the list changes while
//! it looks for the item.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::thread;

use nika_kernel::ids::{PluginName, ProjectKey};
use nika_kernel::view::{PluginInfo, PluginRow, SkillReason};
use serde_json::{Value, json};

use super::{level, nothing, put_skill, refused, set, user_skill};
use crate::features::extensions::domain::{Library, PluginError, SkillEntry};
use crate::features::extensions::infra::fake::FakeLibrary;
use crate::features::extensions::tests::{Setup, not_found};

/// Every file below `root` with its bytes, and every folder, in path order.
fn listing(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path.clone());
                found.push((path, None));
            } else {
                let bytes = fs::read(&path).unwrap();
                found.push((path, Some(bytes)));
            }
        }
    }
    found.sort();
    found
}

/// A library that finds nothing, and runs `during` while it looks.
struct During(Box<dyn Fn() + Send + Sync>);

impl Library for During {
    fn plugins(&self, _root: Option<&Path>) -> Vec<PluginRow> {
        (self.0)();
        Vec::new()
    }

    fn plugin(&self, _id: &PluginName, _root: Option<&Path>) -> Result<PluginInfo, PluginError> {
        Err(PluginError::NotFound)
    }

    fn skills(&self, _root: Option<&Path>) -> Vec<SkillEntry> {
        (self.0)();
        Vec::new()
    }

    fn skill_text(&self, _root: &Path, _folder: &str) -> Result<String, SkillReason> {
        Err(SkillReason::Missing)
    }
}

#[test]
fn pos_other_settings_stay_byte_for_byte() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    // The project has a setting of its own. The store writes the whole file after it, so that
    // the bytes compared below are the store's.
    let mut doc = setup.dir.doc();
    doc["perProject"] = json!({key.as_str(): {"maxAgents": 3}});
    setup.dir.write_config(doc.to_string().as_bytes());
    let patch = json!({"limits": {"maxAgents": 2}, "ui": {"theme": "dark"}});
    setup.settings.set(patch.as_object().unwrap()).unwrap();
    setup.plugin("p@m", "{}");
    let table = setup.real_table();
    let before = setup.dir.config().unwrap();
    let own = || setup.dir.doc()["perProject"][key.as_str()]["maxAgents"].clone();
    assert_eq!(own(), json!(3));

    for scope in ["settings", key.as_str()] {
        set(&table, scope, "plugin", "p@m", json!("on")).unwrap();
        assert_ne!(setup.dir.config().unwrap(), before);
        assert_eq!(own(), json!(3), "{scope}");
        set(&table, scope, "plugin", "p@m", Value::Null).unwrap();
        assert_eq!(setup.dir.config().unwrap(), before, "{scope}");
    }
}

#[test]
fn neg_two_changes_at_once_keep_both() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    for n in 0..40 {
        user_skill(&setup, &format!("s{n}"));
    }
    let table = setup.real_table();

    for scope in ["settings", key.as_str()] {
        let start = Barrier::new(2);
        thread::scope(|threads| {
            for first in [0, 20] {
                let (table, start) = (&table, &start);
                threads.spawn(move || {
                    start.wait();
                    for n in first..first + 20 {
                        set(table, scope, "skill", &format!("s{n}"), json!("off")).unwrap();
                    }
                });
            }
        });
    }

    let doc = setup.dir.doc();
    for map in [
        &doc["defaults"]["skills"],
        &doc["perProject"][key.as_str()]["skills"],
    ] {
        assert_eq!(map.as_object().unwrap().len(), 40);
    }
}

#[test]
fn neg_nothing_is_written_into_the_project() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    setup.plugin("p@m", "{}");
    put_skill(&root.join(".claude/skills"), "theirs");
    let before = listing(&root);
    let table = setup.real_table();

    for state in [json!("off"), Value::Null] {
        set(&table, key.as_str(), "plugin", "p@m", state.clone()).unwrap();
        set(&table, key.as_str(), "skill", "theirs", state).unwrap();
    }

    assert_eq!(listing(&root), before);
}

#[test]
fn neg_a_project_removed_during_the_look_gets_no_entry() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    let projects = Arc::clone(&setup.projects);
    let gone: ProjectKey = key.clone();
    let table = setup.table_of(Arc::new(During(Box::new(move || {
        projects.remove(&gone).unwrap();
    }))));

    let answer = set(&table, key.as_str(), "skill", "theirs", json!("off"));

    assert_eq!(answer, Err(not_found()));
    assert_eq!(setup.dir.doc()["perProject"], json!({}));
    assert_eq!(setup.dir.doc()["projects"], json!([]));
}

#[test]
fn neg_an_entry_cleared_during_the_look_does_not_let_an_unfound_item_in() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    let gone = level(json!({}), json!({"gone": "off"}));
    setup.states(&key, &gone, &nothing());
    let settings = Arc::clone(&setup.settings);
    let cleared = Arc::new(FakeLibrary::new(Err(PluginError::NotFound)));
    let clear = setup.table_of(cleared);
    let table = setup.table_of(Arc::new(During(Box::new(move || {
        set(&clear, "settings", "skill", "gone", Value::Null).unwrap();
    }))));

    let answer = set(&table, "settings", "skill", "gone", json!("on"));

    assert_eq!(answer, Err(refused("skill-missing")));
    assert_eq!(settings.items().skills.len(), 0);
}
