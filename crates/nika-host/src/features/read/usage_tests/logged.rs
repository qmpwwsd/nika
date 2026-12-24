//! What a refresh writes to the host's log: the kind of a failure, once.

use std::fs;
use std::sync::Arc;

use nika_platform::paths::Paths;
use nika_platform::testing::TempDir;

use super::{Rig, S1, S5, key, rig_with};
use crate::shared::demo_project;
use crate::shared::log::HostLog;

/// A rig whose service writes to a log in `temp`.
fn logged(temp: &TempDir) -> (Rig, Paths) {
    let paths = Paths {
        config: temp.path().join("config"),
        state: temp.path().join("state"),
        run: temp.path().join("run"),
    };
    let rig = rig_with(&[]);
    rig.service
        .warning_to(Arc::new(HostLog::open(&paths).unwrap()));
    rig.session(S1, demo_project::DIR);
    rig.session(S5, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.file(key(S5), 0, &[1]);
    (rig, paths)
}

/// Each line without its time.
fn lines(paths: &Paths) -> Vec<String> {
    let text = fs::read_to_string(paths.state.join("logs").join("host.log")).unwrap_or_default();
    text.lines()
        .filter_map(|line| Some(line.split_once(' ')?.1.to_owned()))
        .collect()
}

#[test]
fn neg_a_failure_is_logged_by_its_kind_once_a_refresh() {
    let temp = TempDir::new().unwrap();
    let (rig, paths) = logged(&temp);
    rig.files.fail(&key(S1), true);
    rig.files.fail(&key(S5), true);

    rig.refresh();
    assert_eq!(lines(&paths), ["usage_failed why=scan"]);
    rig.ledgers.fail_loads(true);
    rig.refresh();

    // The ledgers are in memory, so nothing is loaded again.
    assert_eq!(lines(&paths), ["usage_failed why=scan"; 2]);
}

#[test]
fn neg_a_failed_load_and_a_failed_save_are_logged() {
    let temp = TempDir::new().unwrap();
    let (rig, paths) = logged(&temp);
    rig.ledgers.fail_loads(true);
    rig.refresh();
    assert_eq!(lines(&paths), ["usage_failed why=load"]);

    rig.ledgers.fail_loads(false);
    rig.ledgers.fail_saves(true);
    rig.refresh();

    assert_eq!(
        lines(&paths),
        ["usage_failed why=load", "usage_failed why=save"]
    );
}
