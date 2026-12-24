//! What is kept from one refresh to the next: after a failure, of a waiting tail and of a group
//! that is listed no more.

use super::{S1, S2, S5, demo, key, listing, other, other_dir, rig};
use crate::shared::demo_project;

#[test]
fn neg_one_unreadable_file_or_a_failed_save_does_not_stop_the_rest() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.session(S5, demo_project::DIR);
    rig.session(S2, &other_dir().0);
    rig.file(key(S1), 0, &[1]);
    rig.file(key(S5), 1, &[2]);
    rig.file(key(S2), 2, &[4]);
    rig.files.fail(&key(S1), true);
    rig.ledgers.fail_saves(true);

    let done = rig.refresh();

    assert!(!done.complete);
    assert_eq!(rig.ledgers.saves(), 2, "both groups were tried");
    assert_eq!(rig.total(&demo(), &key(S5)), 2);
    assert_eq!(rig.ledger(&demo()).files.get(&key(S1)), None);
    assert_eq!(rig.total(&other(), &key(S2)), 4);

    rig.files.fail(&key(S1), false);
    rig.ledgers.fail_saves(false);
    rig.opened();
    assert!(rig.refresh().complete);
    assert_eq!(rig.opened(), [key(S1)], "tried again");
    assert_eq!(rig.ledgers.kept(&other()), Some(rig.ledger(&other())));
}

#[test]
fn neg_a_failed_scan_leaves_the_entry() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 5, &[1]);
    rig.refresh();
    let before = rig.ledger(&demo());
    rig.file(key(S1), 0, &[1, 2]);
    rig.files.fail(&key(S1), true);

    assert!(!rig.service.refresh().complete);

    assert_eq!(rig.ledger(&demo()), before);
    rig.files.fail(&key(S1), false);
    rig.opened();
    rig.refresh();
    assert_eq!(rig.offsets(), [10], "read on from where it was");
    assert_eq!(rig.total(&demo(), &key(S1)), 3);
}

#[test]
fn neg_a_failed_save_is_tried_again_without_a_change() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.ledgers.fail_saves(true);

    assert!(rig.refresh().complete, "nothing is left to read");
    assert_eq!(rig.ledgers.kept(&demo()), None);
    assert_eq!(rig.total(&demo(), &key(S1)), 1, "memory counts");

    rig.ledgers.fail_saves(false);
    rig.opened();
    rig.refresh();

    assert_eq!(rig.opened(), []);
    assert_eq!(rig.ledgers.kept(&demo()), Some(rig.ledger(&demo())));
    let saves = rig.ledgers.saves();
    rig.refresh();
    assert_eq!(rig.ledgers.saves(), saves, "saved once");
}

#[test]
fn neg_a_ledger_that_cannot_be_loaded_shows_its_group_empty() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.ledgers.fail_loads(true);

    let done = rig.refresh();

    assert!(!done.complete);
    assert_eq!(rig.opened(), []);
    assert_eq!(rig.ledgers.saves(), 0);
    let groups = rig.service.state().groups;
    assert_eq!(groups.len(), 3, "each listed group keeps its row");
    assert!(groups.iter().all(|(_, _, ledger)| ledger.files.is_empty()));

    rig.ledgers.fail_loads(false);
    assert!(rig.refresh().complete);
    assert_eq!(rig.total(&demo(), &key(S1)), 1);
}

#[test]
fn pos_a_ledger_is_loaded_once() {
    let rig = rig();

    rig.refresh();
    rig.refresh();

    assert_eq!(rig.ledgers.loads(), 3, "demo, other and General");
}

#[test]
fn neg_a_group_no_longer_listed_leaves_memory_and_keeps_its_file() {
    let rig = rig();
    rig.session(S2, &other_dir().0);
    rig.file(key(S2), 0, &[1]);
    rig.refresh();
    let kept = rig.ledgers.kept(&other()).unwrap();

    listing(&rig.config, false);
    rig.refresh();

    let groups = rig.service.state().groups;
    assert!(groups.iter().all(|(group, _, _)| *group != other()));
    assert_eq!(rig.ledgers.kept(&other()), Some(kept));
}

#[test]
fn neg_a_waiting_tail_is_read_once_while_unchanged() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.files.tail(&key(S1), 5);

    for expected in [1, 1, 0] {
        assert!(rig.refresh().complete, "a waiting tail is not a backlog");
        assert_eq!(rig.files.scans().len(), expected);
    }

    rig.files.tail(&key(S1), 1);
    rig.refresh();
    assert_eq!(rig.files.scans().len(), 1, "it grew");
}
