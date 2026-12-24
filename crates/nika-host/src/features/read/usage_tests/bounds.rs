//! The bounds of one refresh: the files it opens and the bytes it passes.

use super::{S1, demo, key, rig, sub};
use crate::features::read::app::usage::{BYTES_MAX, FILES_MAX, Refreshed};
use crate::shared::demo_project;

const MIB: u64 = 1024 * 1024;

#[test]
fn pos_a_backlog_over_the_bounds_is_finished_by_later_refreshes() {
    let many = rig();
    many.session(S1, demo_project::DIR);
    for n in 0..2_500 {
        many.file(sub(S1, &format!("a{n}")), 0, &[1]);
    }

    let first = many.refresh();
    assert_eq!((first.files, first.complete), (2_000, false));
    assert_eq!(many.ledgers.kept(&demo()).unwrap().files.len(), 2_000);
    let second = many.refresh();
    assert_eq!((second.files, second.complete), (500, true));
    assert_eq!(many.ledgers.kept(&demo()).unwrap().files.len(), 2_500);

    // One file of 1.5 GiB, in three lines.
    let big = rig();
    big.session(S1, demo_project::DIR);
    let lines = (0..3).map(|n| (512 * MIB, Some(big.entry(1 << n))));
    big.files.put(key(S1), big.now(), lines.collect());

    let first = big.refresh();
    assert_eq!((first.bytes, first.complete), (BYTES_MAX, false));
    let second = big.refresh();
    assert_eq!((second.bytes, second.complete), (512 * MIB, true));
    assert_eq!(big.total(&demo(), &key(S1)), 7);
}

#[test]
fn pos_exactly_the_bound_is_complete() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    for n in 0..FILES_MAX {
        rig.file(sub(S1, &format!("a{n}")), 0, &[1]);
    }

    let done = rig.refresh();

    assert_eq!((done.files, done.complete), (FILES_MAX, true));
}

#[test]
fn neg_waiting_tails_count_against_the_budget() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    for n in 0..70 {
        let key = sub(S1, &format!("a{n}"));
        rig.files.put(key.clone(), rig.now(), Vec::new());
        rig.files.tail(&key, 16 * MIB);
    }

    let first = rig.refresh();

    let expected = Refreshed {
        files: 64,
        bytes: BYTES_MAX,
        complete: false,
    };
    assert_eq!(first, expected);
    let second = rig.refresh();
    assert_eq!((second.files, second.complete), (6, true));
}

#[test]
fn neg_no_scan_is_asked_with_no_budget() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    let line = |len| vec![(len, Some(rig.entry(1)))];
    rig.files.put(key(S1), rig.now(), line(BYTES_MAX));
    rig.files.put(sub(S1, "a1"), rig.now() - 1, line(10));

    let done = rig.refresh();

    let expected = Refreshed {
        files: 1,
        bytes: BYTES_MAX,
        complete: false,
    };
    assert_eq!(done, expected);
    assert_eq!(rig.files.scans(), [(key(S1), 0, BYTES_MAX)]);
    assert!(rig.refresh().complete);
    assert_eq!(rig.files.scans(), [(sub(S1, "a1"), 0, BYTES_MAX)]);
}

#[test]
fn neg_a_scan_gets_only_what_is_left_of_the_budget() {
    let rig = rig();
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig.file(sub(S1, "a1"), 1, &[1]);

    rig.refresh();

    let budgets: Vec<_> = rig.files.scans().into_iter().map(|scan| scan.2).collect();
    assert_eq!(budgets, [BYTES_MAX, BYTES_MAX - 10]);
}
