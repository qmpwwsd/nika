//! The neutral terminal screen: one [`Cell`] per column, as every reader of Claude's screen sees it.
//!
//! The terminal adapter fills it, so no reader needs the terminal or a second width table. A wide
//! character takes two cells: the lead cell holds the text, the second has empty text and the
//! same style (decision D-31).

use std::fmt;
use std::ops::RangeInclusive;

/// The colour of a foreground or a background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    /// The terminal's own colour.
    #[default]
    Default,
    /// A colour of the 256-colour palette.
    Index(u8),
    /// A 24-bit colour.
    Rgb(u8, u8, u8),
}

/// How a cell is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one independent flag per SGR attribute"
)]
pub struct Style {
    /// The text colour.
    pub fg: Color,
    /// The background colour.
    pub bg: Color,
    /// Bold.
    pub bold: bool,
    /// Faint.
    pub dim: bool,
    /// Italic.
    pub italic: bool,
    /// Underlined.
    pub underline: bool,
    /// Foreground and background swapped.
    pub reverse: bool,
}

/// One column of one row.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Cell {
    /// The character and its combining marks; empty when the cell was never written, and in the
    /// second cell of a wide character.
    pub text: String,
    /// How the cell is drawn.
    pub style: Style,
    /// The cell's part of a wide character.
    pub wide: Wide,
}

/// `text` is the user's screen: it is counted, never printed.
impl fmt::Debug for Cell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cell")
            .field("chars", &self.text.chars().count())
            .field("style", &self.style)
            .field("wide", &self.wide)
            .finish()
    }
}

/// A cell's part of a wide character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wide {
    /// A character one column wide.
    #[default]
    No,
    /// The first column of a wide character.
    Lead,
    /// The second column of a wide character.
    Rest,
}

/// The columns a screen may have.
pub const COLS: RangeInclusive<u16> = 40..=400;

/// The rows a screen may have.
pub const ROWS: RangeInclusive<u16> = 10..=200;

/// The size of a terminal within [`COLS`] and [`ROWS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    cols: u16,
    rows: u16,
}

impl Size {
    /// 120 columns by 40 rows.
    pub const DEFAULT: Self = Self {
        cols: 120,
        rows: 40,
    };

    /// A size, or `None` when a side is outside [`COLS`] or [`ROWS`].
    #[must_use]
    pub const fn new(cols: u16, rows: u16) -> Option<Self> {
        let fits = cols >= *COLS.start()
            && cols <= *COLS.end()
            && rows >= *ROWS.start()
            && rows <= *ROWS.end();
        if fits {
            Some(Self { cols, rows })
        } else {
            None
        }
    }

    /// The columns.
    #[must_use]
    pub const fn cols(self) -> u16 {
        self.cols
    }

    /// The rows.
    #[must_use]
    pub const fn rows(self) -> u16 {
        self.rows
    }
}

/// The terminal cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    /// The column, from 0.
    pub col: u16,
    /// The row, from 0.
    pub row: u16,
    /// Whether it is shown.
    pub visible: bool,
}

/// One row of the screen.
#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    cells: Vec<Cell>,
}

/// The width only, never the text.
impl fmt::Debug for Row {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Row")
            .field("cells", &self.cells.len())
            .finish_non_exhaustive()
    }
}

impl Row {
    /// A row of these cells.
    #[must_use]
    pub fn new(cells: Vec<Cell>) -> Self {
        Self { cells }
    }

    /// The cells, one per column.
    #[must_use]
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// The row's text: a cell never written is a space, the second cell of a wide character adds
    /// nothing and the spaces at the end are cut. A no-break space stays.
    #[must_use]
    pub fn text(&self) -> String {
        let joined: String = self
            .cells
            .iter()
            .filter(|cell| cell.wide != Wide::Rest)
            .map(|cell| match cell.text.as_str() {
                "" => " ",
                text => text,
            })
            .collect();
        joined.trim_end_matches(' ').to_owned()
    }
}

/// What the terminal shows.
#[derive(Clone, PartialEq, Eq)]
pub struct Screen {
    /// The rows, top first.
    pub rows: Vec<Row>,
    /// The cursor.
    pub cursor: Cursor,
    /// The width in columns.
    pub cols: u16,
    /// Whether the alternate screen is shown.
    pub alt: bool,
}

/// The size and the cursor, never the rows.
impl fmt::Debug for Screen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Screen")
            .field("cols", &self.cols)
            .field("rows", &self.rows.len())
            .field("cursor", &self.cursor)
            .field("alt", &self.alt)
            .finish()
    }
}

impl Screen {
    /// The text of every row, as [`Row::text`] gives it.
    #[must_use]
    pub fn texts(&self) -> Vec<String> {
        self.rows.iter().map(Row::text).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, Color, Row, Size, Style, Wide};
    use crate::fixture::{row, screen, spans};

    fn cell(text: &str) -> Cell {
        Cell {
            text: text.to_owned(),
            ..Cell::default()
        }
    }

    #[test]
    fn pos_size_accepts_the_bounds() {
        for (c, r) in [(40, 10), (120, 40), (400, 200)] {
            assert!(Size::new(c, r).is_some());
        }
        assert_eq!((Size::DEFAULT.cols(), Size::DEFAULT.rows()), (120, 40));
    }

    #[test]
    fn neg_size_refuses_what_is_outside() {
        for (c, r) in [(39, 40), (401, 40), (120, 9), (120, 201), (0, 0)] {
            assert!(Size::new(c, r).is_none(), "{c}x{r}");
        }
    }

    #[test]
    fn pos_a_row_keeps_no_break_spaces_and_loses_trailing_spaces() {
        assert_eq!(row("\u{276f}\u{a0}hi   ").text(), "\u{276f}\u{a0}hi");
    }

    #[test]
    fn pos_a_row_that_ends_in_a_no_break_space_keeps_it() {
        assert_eq!(row("\u{276f}\u{a0}  ").text(), "\u{276f}\u{a0}");
    }

    #[test]
    fn pos_an_unwritten_cell_reads_as_a_space() {
        let cells = vec![cell("a"), Cell::default(), cell("b")];
        assert_eq!(Row::new(cells).text(), "a b");
    }

    #[test]
    fn pos_a_wide_character_takes_two_cells_and_one_text() {
        let line = row("\u{65e5}x");
        let cells = line.cells();
        let parts: Vec<(Wide, &str)> = cells.iter().map(|c| (c.wide, c.text.as_str())).collect();
        assert_eq!(
            parts,
            [(Wide::Lead, "\u{65e5}"), (Wide::Rest, ""), (Wide::No, "x")]
        );
        assert_eq!(cells[0].style, cells[1].style);
        assert_eq!(line.text(), "\u{65e5}x");
    }

    #[test]
    fn pos_row_text_joins_the_cells_of_all_styles() {
        let bold = Style {
            bold: true,
            fg: Color::Index(3),
            ..Style::default()
        };
        assert_eq!(
            spans(&[("ab", Style::default()), ("cd", bold)]).text(),
            "abcd"
        );
        assert_eq!(Row::new(Vec::new()).text(), "");
    }

    #[test]
    fn neg_spans_without_text_add_nothing_to_a_row() {
        let plain = Style::default();
        assert_eq!(spans(&[("", plain), ("", plain), ("x", plain)]).text(), "x");
    }

    #[test]
    fn neg_debug_of_a_cell_prints_no_text() {
        let out = format!("{:?}", cell("s3cret"));
        assert!(!out.contains("s3cret"), "{out}");
        assert!(out.contains("chars: 6"), "{out}");
    }

    #[test]
    fn neg_debug_of_a_row_prints_no_text() {
        let out = format!("{:?}", Row::new(vec![cell("q"), cell("z")]));
        assert_eq!(out, "Row { cells: 2, .. }");
    }

    #[test]
    fn neg_debug_of_a_screen_prints_no_text() {
        let shown = screen(40, vec![row("s3cret")], Some((1, 0)));
        let out = format!("{shown:?}");
        assert!(!out.contains('3'), "{out}");
        assert!(out.contains("cols: 40, rows: 1"), "{out}");
    }

    #[test]
    fn pos_texts_gives_the_text_of_every_row() {
        let screen = screen(10, vec![row("a"), row(""), row("b  ")], None);
        assert_eq!(screen.texts(), ["a", "", "b"]);
    }
}
