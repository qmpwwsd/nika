//! What a refresh does with a ledger that no new line changes.

use std::sync::Arc;
use std::time::Duration;

use super::{Rig, S1, demo, key, rig};
use crate::features::read::domain::ledger::Ledger;
use crate::shared::demo_project;

const DAY: Duration = Duration::from_hours(24);

fn shared(rig: &Rig) -> Arc<Ledger> {
    let groups = rig.service.state().groups;
    let found = groups.into_iter().find(|group| group.0 == demo());
    found.unwrap().2
}

#[test]
fn neg_old_hours_leave_a_ledger_that_did_not_change() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.refresh();
    let saves = rig.ledgers.saves();

    rig.clock.advance(DAY * 31);
    rig.refresh();

    assert!(shared(&rig).files.is_empty(), "the hours are too old");
    assert_eq!(rig.ledgers.kept(&demo()), Some(Ledger::default()));
    assert_eq!(rig.ledgers.saves(), saves + 1);
}

#[test]
fn pos_a_ledger_with_nothing_to_drop_is_left_as_it_is() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.refresh();
    let (before, saves) = (shared(&rig), rig.ledgers.saves());

    rig.clock.advance(DAY);
    rig.refresh();

    assert!(Arc::ptr_eq(&before, &shared(&rig)), "not cloned");
    assert_eq!(rig.ledgers.saves(), saves);
}

#[test]
fn neg_a_scan_that_read_nothing_and_did_not_finish_is_made_again() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.files.stall(&key(S1), true);
    assert!(!rig.refresh().complete);
    rig.files.stall(&key(S1), false);
    rig.opened();

    rig.refresh();

    assert_eq!(rig.opened(), [key(S1)]);
    assert_eq!(rig.total(&demo(), &key(S1)), 1);
}
