//! Generated hostile screens: every public reader returns, none panics, and what it returns is
//! bounded. A failure names the seed, the number and the size of the screen, never its rows.

mod fixtures;
mod generate;
mod oversized;
mod readers;

use std::panic::{AssertUnwindSafe, catch_unwind};

use generate::{Generator, SEED};
use readers::{Seen, read_all};

use crate::screen::{Cursor, Row, Screen};

/// The sizes and how many screens of each. The large ones are fewer: a debug build reads them
/// slowly (ruling P4).
const SIZES: [(u16, u16, usize); 5] = [
    (1, 1, 600),
    (20, 3, 600),
    (40, 10, 600),
    (120, 40, 150),
    (400, 200, 50),
];

#[test]
fn neg_no_reader_panics_on_generated_screens() {
    let mut generator = Generator::new(SEED);
    let mut unchanged = Seen::default();
    let mut seen = Seen::default();
    let mut left: Vec<usize> = SIZES.iter().map(|size| size.2).collect();
    let mut number = 0;
    // Each fixture as it is, counted apart: these must not hide a blind generator.
    for (at, fixture) in generator.fixtures.iter().enumerate() {
        let read = catch_unwind(AssertUnwindSafe(|| read_all(fixture, &mut unchanged)));
        assert!(read.is_ok(), "a reader failed on fixture {at}");
    }
    unchanged.assert_not_blind();
    // The sizes in turn, until each has had its count.
    while left.iter().any(|&n| n > 0) {
        for (&(cols, rows, _), left) in SIZES.iter().zip(&mut left) {
            if *left == 0 {
                continue;
            }
            *left -= 1;
            let screen = generator.screen(cols, rows);
            let read = catch_unwind(AssertUnwindSafe(|| read_all(&screen, &mut seen)));
            assert!(
                read.is_ok(),
                "a reader failed: seed {SEED:#x}, screen {number}, size {cols}x{rows}"
            );
            number += 1;
        }
    }
    seen.assert_not_blind();
}

#[test]
fn neg_no_reader_panics_on_an_empty_screen_or_a_hidden_cursor() {
    let mut seen = Seen::default();
    let shown = |rows: Vec<Row>, visible| Screen {
        rows,
        cursor: Cursor {
            col: 0,
            row: 0,
            visible,
        },
        cols: 0,
        alt: true,
    };
    for visible in [false, true] {
        read_all(&shown(Vec::new(), visible), &mut seen);
        read_all(&shown(vec![Row::new(Vec::new())], visible), &mut seen);
    }
    for mut screen in fixtures::screens() {
        screen.cursor.visible = false;
        read_all(&screen, &mut seen);
    }
}
