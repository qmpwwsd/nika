//! A transcript that another group lists now is counted in that group only, and `complete`
//! while the list of groups changes.

use std::path::Path;

use nika_kernel::ids::ProjectKey;
use nika_kernel::view::GroupKey;
use serde_json::json;

use super::summary::seen_at_scans;
use super::{OUTSIDE, Rig, S1, S2, S3, demo, key, listing, other, other_dir, rig, sub};
use crate::features::read::domain::ledger::{FileUsage, Ledger, LedgerFiles, UsageKey};
use crate::shared::config_fixture::ConfigDir;
use crate::shared::demo_project;

/// The folder `app` inside the demo project, and its key.
fn nested_dir() -> (String, ProjectKey) {
    let dir = Path::new(demo_project::DIR).join("app");
    let key = nika_platform::paths::project_key_for(&dir).unwrap();
    (dir.to_str().unwrap().to_owned(), key)
}

/// The config that lists the demo project and, when `both`, the folder inside it.
fn listing_nested(config: &ConfigDir, both: bool) {
    let (dir, key) = nested_dir();
    let mut projects = vec![json!({
        "key": demo_project::key(), "dir": demo_project::DIR, "name": "demo",
    })];
    if both {
        projects.push(json!({"key": key, "dir": dir, "name": "app"}));
    }
    let doc = json!({"version": 2, "projects": projects, "perProject": {}});
    config.write_config(doc.to_string().as_bytes());
}

/// `keys` are counted in `now` and not in `before`, in memory and on disk.
fn assert_moved(rig: &Rig, before: &GroupKey, now: &GroupKey, keys: &[UsageKey]) {
    let (left, got) = (rig.ledger(before), rig.ledger(now));
    let saved = |group| rig.ledgers.kept(group).unwrap();
    for one in keys {
        assert!(!left.files.contains_key(one), "{one} stayed in memory");
        assert!(!saved(before).files.contains_key(one), "{one} stayed saved");
        assert!(got.files.contains_key(one), "{one} did not move");
        assert!(saved(now).files.contains_key(one), "{one} is not saved");
    }
}

#[test]
fn neg_a_session_of_general_is_not_counted_twice_when_its_project_is_listed() {
    let rig = rig();
    listing(&rig.config, false);
    rig.session(S3, &other_dir().0);
    rig.file(key(S3), 0, &[1]);
    rig.file(sub(S3, "a1"), 0, &[2]);
    rig.refresh();
    assert_eq!(rig.total(&GroupKey::General, &key(S3)), 1);

    listing(&rig.config, true);
    rig.refresh();

    let keys = [key(S3), sub(S3, "a1")];
    assert_moved(&rig, &GroupKey::General, &other(), &keys);
    assert_eq!(rig.total(&other(), &sub(S3, "a1")), 2);
}

#[test]
fn neg_a_session_of_an_outer_folder_is_not_counted_twice_when_the_nested_one_is_listed() {
    let rig = rig();
    let (dir, inner) = nested_dir();
    let inner = GroupKey::Project(inner);
    listing_nested(&rig.config, false);
    rig.session(S1, &dir);
    rig.file(key(S1), 0, &[1]);
    rig.refresh();
    assert_eq!(rig.total(&demo(), &key(S1)), 1);

    listing_nested(&rig.config, true);
    rig.refresh();

    assert_moved(&rig, &demo(), &inner, &[key(S1)]);
}

#[test]
fn neg_a_session_that_moves_back_is_counted_again_although_its_tail_waits() {
    let rig = rig();
    listing(&rig.config, false);
    rig.session(S3, &other_dir().0);
    rig.file(key(S3), 0, &[1]);
    rig.files.tail(&key(S3), 5);
    rig.refresh();
    // The second refresh finds the tail alone, and remembers it.
    rig.refresh();

    listing(&rig.config, true);
    rig.refresh();
    listing(&rig.config, false);
    rig.refresh();

    assert_eq!(rig.total(&GroupKey::General, &key(S3)), 1);
}

#[test]
fn neg_an_entry_that_no_group_lists_stays() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.refresh();

    rig.source.transcripts.lock().unwrap().clear();
    rig.refresh();

    assert_eq!(rig.total(&demo(), &key(S1)), 1);
}

#[test]
fn neg_a_group_that_did_not_load_is_cleared_once_it_loads() {
    let rig = rig();
    let held = FileUsage {
        mtime_ms: rig.now(),
        hours: [((rig.hour(), rig.entry(1).model), rig.entry(1).tokens)].into(),
        ..FileUsage::default()
    };
    let general = Ledger {
        files: [(key(S3), held)].into(),
    };
    rig.ledgers.save(&GroupKey::General, &general).unwrap();
    rig.ledgers.fail_load_of(&GroupKey::General, true);
    rig.session(S3, OUTSIDE);
    rig.session(S3, &other_dir().0);
    rig.source.transcripts.lock().unwrap().remove(0);
    rig.file(key(S3), 0, &[1]);

    rig.refresh();

    assert_eq!(rig.total(&other(), &key(S3)), 1);
    assert_eq!(rig.ledgers.kept(&GroupKey::General), Some(general));

    rig.ledgers.fail_load_of(&GroupKey::General, false);
    rig.refresh();

    assert_moved(&rig, &GroupKey::General, &other(), &[key(S3)]);
}

#[test]
fn neg_complete_is_false_until_the_outer_project_has_the_sessions_of_a_removed_one() {
    let rig = rig();
    let (dir, inner) = nested_dir();
    let inner = GroupKey::Project(inner);
    listing_nested(&rig.config, true);
    rig.session(S1, &dir);
    rig.file(key(S1), 0, &[1]);
    assert!(rig.refresh().complete);

    listing_nested(&rig.config, false);
    let seen = seen_at_scans(&rig);
    assert!(rig.refresh().complete);

    assert_eq!(*seen.lock().unwrap(), [false]);
    assert!(rig.service.state().complete);
    assert_eq!(rig.total(&demo(), &key(S1)), 1);

    listing_nested(&rig.config, true);
    rig.refresh();

    assert_moved(&rig, &demo(), &inner, &[key(S1)]);
}

#[test]
fn neg_complete_is_false_while_a_group_listed_for_the_first_time_is_read() {
    let rig = rig();
    listing(&rig.config, false);
    rig.session(S1, demo_project::DIR);
    rig.session(S2, &other_dir().0);
    rig.file(key(S1), 0, &[1]);
    rig.file(key(S2), 0, &[2]);
    assert!(rig.refresh().complete);

    listing(&rig.config, true);
    let seen = seen_at_scans(&rig);
    assert!(rig.refresh().complete);

    assert_eq!(*seen.lock().unwrap(), [false]);
    assert!(rig.service.state().complete);
}

#[test]
fn neg_complete_is_false_while_a_removed_group_that_is_listed_again_is_read() {
    let rig = rig();
    rig.session(S2, &other_dir().0);
    rig.file(key(S2), 0, &[1]);
    rig.refresh();
    listing(&rig.config, false);
    assert!(rig.refresh().complete);
    rig.file(key(S2), 0, &[1, 2]);

    listing(&rig.config, true);
    let seen = seen_at_scans(&rig);
    assert!(rig.refresh().complete);

    assert_eq!(*seen.lock().unwrap(), [false]);
    assert!(rig.service.state().complete);
    assert_eq!(rig.total(&other(), &key(S2)), 3, "nothing counts twice");
    assert_eq!(rig.total(&demo(), &key(S2)), 0);
    assert_eq!(rig.total(&GroupKey::General, &key(S2)), 0);
}

#[test]
fn pos_a_new_name_or_order_of_the_groups_keeps_complete() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    assert!(rig.refresh().complete);
    let (dir, other_key) = other_dir();
    let doc = json!({"version": 2, "perProject": {}, "projects": [
        {"key": other_key, "dir": dir, "name": "second"},
        {"key": demo_project::key(), "dir": demo_project::DIR, "name": "first"},
    ]});
    rig.config.write_config(doc.to_string().as_bytes());
    rig.file(key(S1), 0, &[1, 2]);
    let seen = seen_at_scans(&rig);

    rig.refresh();

    assert_eq!(*seen.lock().unwrap(), [true]);
    let groups = rig.service.state().groups;
    let names: Vec<_> = groups.iter().map(|group| group.1.as_str()).collect();
    assert_eq!(names, ["second", "first", "general"]);
}
