//! The generator: xorshift64 with a fixed seed.

use std::collections::BTreeMap;

use super::{fixtures, oversized};
use crate::fixture::row;
use crate::screen::{Cell, Cursor, Row, Screen, Wide};

pub(super) const SEED: u64 = 0x6e69_6b61;

/// What a random cell or a repeated rule row is drawn from.
const CHARS: [char; 16] = [
    ' ', ' ', '\u{a0}', '\u{276f}', '\u{2500}', '\u{2594}', '\u{2502}', '1', '2', '?', '.',
    '\u{b7}', '\u{65e5}', '\u{301}', '\u{fffd}', '\u{2026}',
];

/// A mode line with a no-break space, which no fixture has. The survey pair, the preview box and
/// the task list come with the rows of the fixtures.
const NBSP_MODE: &str = "  \u{23f5}\u{23f5}\u{a0}auto mode on (shift+tab to cycle)";

/// Screens up to this width have every row as wide as the screen, and so does every fifth one of
/// the wider ones; a debug build pays for each cell of the others.
const ALWAYS_FULL: u16 = 40;

pub(super) struct Generator {
    state: u64,
    /// The screens made of each width, to fill every fifth of the wide ones.
    made: BTreeMap<u16, usize>,
    pub(super) fixtures: Vec<Screen>,
    /// Every row of every fixture.
    pool: Vec<Row>,
}

impl Generator {
    pub(super) fn new(seed: u64) -> Self {
        let mut fixtures = fixtures::screens();
        fixtures.extend(oversized::screens());
        let pool = fixtures.iter().flat_map(|s| s.rows.clone()).collect();
        Self {
            state: seed,
            made: BTreeMap::new(),
            fixtures,
            pool,
        }
    }

    /// A number below `n`; 0 when `n` is 0.
    fn below(&mut self, n: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        usize::try_from(self.state % u64::try_from(n.max(1)).unwrap()).unwrap()
    }

    fn pick<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len())]
    }

    /// One cell, its text and its part of a wide character drawn apart.
    fn cell(&mut self) -> Cell {
        let text = match self.below(4) {
            0 => String::new(),
            _ => self.pick(&CHARS).to_string(),
        };
        Cell {
            text,
            wide: self.pick(&[Wide::No, Wide::Lead, Wide::Rest]),
            ..Cell::default()
        }
    }

    /// One row of at most `cols` cells.
    fn row(&mut self, cols: usize) -> Row {
        let made = match self.below(13) {
            0 | 1 => {
                let long = self.below(cols + 1).min(60);
                row(&(0..long).map(|_| self.pick(&CHARS)).collect::<String>())
            }
            // As wide as the screen.
            2 => row(&(0..cols).map(|_| self.pick(&CHARS)).collect::<String>()),
            // One rule character, repeated.
            3 => row(&self
                .pick(&['\u{2500}', '\u{2594}'])
                .to_string()
                .repeat(cols)),
            4 => row(NBSP_MODE),
            5 => row(""),
            // Cells as a broken adapter could give them: a Rest without its Lead, a Lead
            // without its Rest, a mark alone, no text.
            6 => {
                let long = self.below(cols + 1).min(60);
                Row::new((0..long).map(|_| self.cell()).collect())
            }
            kind => {
                let at = self.below(self.pool.len());
                let full = self.pool[at].clone();
                if kind < 10 {
                    full
                } else {
                    let keep = self.below(full.cells().len() + 1);
                    Row::new(full.cells()[..keep].to_vec())
                }
            }
        };
        fitted(&made, cols)
    }

    /// A screen of this size: random rows, or a fixture at the bottom of them, at times with
    /// some of its rows replaced.
    pub(super) fn screen(&mut self, cols: u16, rows: u16) -> Screen {
        let (wide, high) = (usize::from(cols), usize::from(rows));
        let cursor = Cursor {
            col: self.pick(&[0, 2, cols - 1, cols, u16::MAX]),
            row: self.pick(&[0, rows / 2, rows - 1, rows, u16::MAX]),
            visible: self.below(4) > 0,
        };
        let alt = self.below(2) == 0;
        let mut shown = Screen {
            rows: Vec::new(),
            cursor,
            cols,
            alt,
        };
        let whole = (self.below(3) == 0).then(|| {
            let at = self.below(self.fixtures.len());
            self.fixtures[at].clone()
        });
        let under = whole.as_ref().map_or(0, |s| s.rows.len().min(high));
        shown.rows = (under..high).map(|_| self.row(wide)).collect();
        if let Some(fixture) = whole {
            self.place(&mut shown, &fixture, under);
        }
        let made = self.made.entry(cols).or_default();
        *made += 1;
        if cols <= ALWAYS_FULL || (*made).is_multiple_of(5) {
            for line in &mut shown.rows {
                *line = padded(line, usize::from(shown.cols));
            }
        }
        shown
    }

    /// The last `under` rows of `fixture` at the bottom of `shown`, its cursor moved with them.
    fn place(&mut self, shown: &mut Screen, fixture: &Screen, under: usize) {
        let cut = fixture.rows.len() - under;
        let above = shown.rows.len();
        let wide = usize::from(shown.cols);
        // In its own width and rows, a fixture reads as its tests read it.
        let exact = self.below(2) == 0;
        if exact && fixture.cols <= shown.cols && shown.cols <= 120 {
            shown.cols = fixture.cols;
        }
        let cols = usize::from(shown.cols).min(wide);
        for (i, line) in fixture.rows.iter().skip(cut).enumerate() {
            let replaced = !exact && self.below(8) == 0;
            let line = if replaced {
                self.row(cols)
            } else {
                fitted(line, cols)
            };
            debug_assert_eq!(shown.rows.len(), above + i);
            shown.rows.push(line);
        }
        let row = usize::from(fixture.cursor.row).checked_sub(cut);
        if let Some(row) = row.filter(|&row| row < under && (exact || self.below(2) == 0)) {
            shown.cursor = Cursor {
                col: fixture.cursor.col,
                row: u16::try_from(above + row).unwrap(),
                visible: true,
            };
            shown.alt = fixture.alt;
        }
    }
}

/// `line` cut to `cols` cells; the cut may split a wide character.
fn fitted(line: &Row, cols: usize) -> Row {
    let cells = line.cells();
    Row::new(cells.get(..cols).unwrap_or(cells).to_vec())
}

/// `line` filled with cells never written up to `cols`, as a real screen has it.
fn padded(line: &Row, cols: usize) -> Row {
    let mut cells = line.cells().to_vec();
    cells.resize(cols, Cell::default());
    Row::new(cells)
}
