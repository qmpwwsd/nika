//! What a clock that was wrong once leaves: an hour is kept or dropped by the time of its file,
//! and the clock only takes out whole entries, which are then read again.

use std::time::Duration;

use super::{HOUR_MS, Rig, S1, demo, key, rig};
use crate::features::read::domain::ledger::Entry;
use crate::shared::demo_project;

const HOUR: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

/// A rig that can be set back: it starts 100 days on.
fn late() -> Rig {
    let rig = rig();
    rig.clock.advance(DAY * 100);
    rig.session(S1, demo_project::DIR);
    rig
}

#[test]
fn neg_a_clock_72_h_back_once_loses_nothing() {
    let rig = late();
    rig.file(key(S1), 0, &[9]);
    rig.refresh();

    rig.clock.rewind(HOUR * 72);
    rig.refresh();
    rig.clock.advance(HOUR * 72);
    rig.refresh();

    assert_eq!(rig.total(&demo(), &key(S1)), 9);
}

#[test]
fn neg_a_first_scan_with_the_clock_48_h_back_loses_nothing() {
    let rig = late();
    rig.file(key(S1), 0, &[9]);

    rig.clock.rewind(HOUR * 48);
    rig.refresh();
    rig.clock.advance(HOUR * 48);
    rig.refresh();

    assert_eq!(rig.total(&demo(), &key(S1)), 9);
}

/// A transcript of 9 tokens, changed 25 days ago, whose last line may have no newline yet.
fn old_file(rig: &Rig, tail: u64) {
    let changed = rig.now() - 25 * 24 * HOUR_MS;
    let entry = Entry {
        hour: changed / HOUR_MS,
        ..rig.entry(9)
    };
    rig.files.put(key(S1), changed, vec![(10, Some(entry))]);
    rig.files.tail(&key(S1), tail);
}

/// The clock runs 10 days ahead for one refresh, after two right ones.
fn once_ahead(rig: &Rig) {
    rig.refresh();
    rig.refresh();
    assert_eq!(rig.total(&demo(), &key(S1)), 9);
    rig.clock.advance(DAY * 10);
    rig.refresh();
    assert_eq!(rig.total(&demo(), &key(S1)), 0, "the whole entry is old");
    rig.clock.rewind(DAY * 10);
    rig.refresh();
}

#[test]
fn neg_a_clock_10_days_ahead_once_loses_nothing() {
    let rig = late();
    old_file(&rig, 0);

    once_ahead(&rig);

    assert_eq!(rig.total(&demo(), &key(S1)), 9);
}

#[test]
fn neg_a_clock_ahead_once_leaves_no_waiting_tail_behind() {
    let rig = late();
    old_file(&rig, 5);

    once_ahead(&rig);

    assert_eq!(rig.total(&demo(), &key(S1)), 9);
}

#[test]
fn neg_an_hour_far_after_the_files_mtime_is_dropped() {
    let rig = late();
    let changed = rig.now() - 10 * 24 * HOUR_MS;
    let at = |ahead| Entry {
        hour: changed / HOUR_MS + ahead,
        ..rig.entry(1)
    };
    let lines = vec![(10, Some(at(24))), (10, Some(at(25)))];
    rig.files.put(key(S1), changed, lines);

    rig.refresh();

    let ledger = rig.ledger(&demo());
    let hours: Vec<_> = ledger.files[&key(S1)].hours.keys().map(|k| k.0).collect();
    assert_eq!(hours, [changed / HOUR_MS + 24]);
}
