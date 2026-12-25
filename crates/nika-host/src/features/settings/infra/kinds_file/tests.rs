//! Tests of `kinds.json`, over real files.

use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nika_kernel::error::ErrorCode;
use nika_kernel::ids::{KindIcon, KindName, ModelRole};
use nika_platform::user::current_owner;
use serde_json::{Value, json};

use super::*;
use crate::shared::config_fixture::ConfigDir;

fn file(dir: &ConfigDir) -> KindsFile {
    KindsFile::new(&dir.paths, current_owner().unwrap(), Arc::new(|_, _| {}))
}

fn kind(name: &str) -> Kind {
    Kind {
        name: KindName::parse(name).unwrap(),
        label: "A1".to_owned(),
        icon: KindIcon::Bot,
        role: ModelRole::Builder,
    }
}

#[test]
fn pos_a_missing_file_has_no_kinds_and_no_warning() {
    let dir = ConfigDir::new();

    let (kinds, warnings, state) = file(&dir).load();

    assert_eq!((kinds, warnings), (vec![], vec![]));
    assert_eq!(state, KindsState::Missing);
}

#[test]
fn pos_a_save_writes_version_1_and_the_kinds_private_to_the_user() {
    let dir = ConfigDir::new();
    let file = file(&dir);

    file.save(&[kind("a1")]).unwrap();

    let text = fs::read_to_string(dir.paths.kinds_file()).unwrap();
    assert!(text.ends_with("}\n"), "{text}");
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        json!({"version": 1, "kinds": [
            {"name": "a1", "label": "A1", "icon": "bot", "role": "builder"},
        ]})
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.paths.kinds_file()).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }
    assert_eq!(file.load(), (vec![kind("a1")], vec![], KindsState::Read));
}

#[test]
fn neg_a_file_that_cannot_be_used_is_refused_and_never_replaced() {
    let dir = ConfigDir::new();
    let file = file(&dir);
    fs::write(dir.paths.kinds_file(), "{").unwrap();

    let (kinds, warnings, state) = file.load();
    let error = file.save(&[kind("a1")]).unwrap_err();

    assert_eq!(kinds, []);
    assert_eq!(warnings, [UNUSABLE]);
    assert_eq!(state, KindsState::Refused);
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert_eq!(fs::read_to_string(dir.paths.kinds_file()).unwrap(), "{");
}

/// Fails unless `file` lists none of the user's kinds, says so once and refuses a save.
fn assert_refused(file: &KindsFile) {
    assert_eq!(
        file.load(),
        (vec![], vec![UNUSABLE.to_owned()], KindsState::Refused)
    );
    let error = file.save(&[kind("a1")]).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
}

#[test]
fn neg_a_folder_in_the_files_place_is_refused_and_stays() {
    let dir = ConfigDir::new();
    fs::create_dir(dir.paths.kinds_file()).unwrap();

    assert_refused(&file(&dir));

    assert!(dir.paths.kinds_file().is_dir());
    assert_eq!(fs::read_dir(dir.paths.kinds_file()).unwrap().count(), 0);
}

#[test]
fn neg_a_file_with_a_second_hard_link_is_refused_and_stays() {
    let dir = ConfigDir::new();
    let text = r#"{"version":1,"kinds":[]}"#;
    let other = dir.tmp.path().join("again.json");
    fs::write(&other, text).unwrap();
    fs::hard_link(&other, dir.paths.kinds_file()).unwrap();

    assert_refused(&file(&dir));

    assert_eq!(fs::read_to_string(dir.paths.kinds_file()).unwrap(), text);
    assert_eq!(fs::read_to_string(other).unwrap(), text);
}

#[test]
fn neg_a_save_loads_only_once_it_holds_the_lock() {
    let dir = ConfigDir::new();
    let file = file(&dir);
    let held = file.lock.lock().unwrap();

    thread::scope(|scope| {
        let save = scope.spawn(|| file.save(&[kind("a1")]));
        thread::sleep(Duration::from_millis(50));
        assert!(!save.is_finished(), "a save waits for the lock");
        // A load made before the lock was taken would not see this, and would replace it.
        fs::write(dir.paths.kinds_file(), "{").unwrap();
        drop(held);
        let error = save.join().unwrap().unwrap_err();
        assert_eq!(error.code, ErrorCode::Unavailable);
    });

    assert_eq!(fs::read_to_string(dir.paths.kinds_file()).unwrap(), "{");
}
