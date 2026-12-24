//! The terminal model of an agent: its bytes in, a [`Screen`] out.
//!
//! The only place that knows the crate `vt100`. It keeps no scrollback (decision D-38) and
//! answers no query of the program it reads.

use std::fmt;
use std::num::NonZeroU16;

use crate::screen::{Cell, Color, Cursor, Row, Screen, Size, Style, Wide};

#[cfg(test)]
mod corpus;
mod repaint;
#[cfg(test)]
mod tests;

/// The screen of one agent's terminal, built from the bytes the agent wrote.
///
/// `vt100` may panic on hostile input and `Term` does not catch it: the caller guards each call
/// and throws the `Term` away after a panic.
pub struct Term {
    parser: vt100::Parser,
    size: Size,
}

/// The size only: the screen is the user's and is never printed.
impl fmt::Debug for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Term")
            .field("cols", &self.size.cols())
            .field("rows", &self.size.rows())
            .finish_non_exhaustive()
    }
}

/// A side of a [`Size`], which is never 0; `vt100` takes no 0.
fn side(cells: u16) -> NonZeroU16 {
    NonZeroU16::new(cells).unwrap_or(NonZeroU16::MIN)
}

impl Term {
    /// An empty screen of this size.
    #[must_use]
    pub fn new(size: Size) -> Self {
        Self {
            parser: vt100::Parser::new(side(size.rows()), side(size.cols()), 0),
            size,
        }
    }

    /// Reads the next bytes of the agent; they may end inside a character or a sequence.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
    }

    /// Changes the size.
    pub fn resize(&mut self, size: Size) {
        self.parser
            .screen_mut()
            .set_size(side(size.rows()), side(size.cols()));
        self.size = size;
    }

    /// The size.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// What the terminal shows now.
    #[must_use]
    pub fn screen(&self) -> Screen {
        let shown = self.parser.screen();
        let (row, col) = shown.cursor_position();
        Screen {
            rows: (0..self.size.rows()).map(|at| self.row(at)).collect(),
            cursor: Cursor {
                col,
                row,
                visible: !shown.hide_cursor(),
            },
            cols: self.size.cols(),
            alt: shown.alternate_screen(),
        }
    }

    /// Whether the program asked for bracketed paste.
    #[must_use]
    pub fn bracketed_paste(&self) -> bool {
        self.parser.screen().bracketed_paste()
    }

    /// The cells of one row. The second cell of a wide character takes its lead's style
    /// (decision D-31): `vt100` leaves it the default one.
    fn row(&self, at: u16) -> Row {
        let shown = self.parser.screen();
        let mut cells: Vec<Cell> = Vec::with_capacity(usize::from(self.size.cols()));
        for col in 0..self.size.cols() {
            let mut cell = shown.cell(at, col).map_or_default(converted);
            if cell.wide == Wide::Rest
                && let Some(lead) = cells.last()
            {
                cell.style = lead.style;
            }
            cells.push(cell);
        }
        Row::new(cells)
    }
}

fn converted(cell: &vt100::Cell) -> Cell {
    let wide = if cell.is_wide() {
        Wide::Lead
    } else if cell.is_wide_continuation() {
        Wide::Rest
    } else {
        Wide::No
    };
    Cell {
        text: cell.contents().to_owned(),
        style: Style {
            fg: colour(cell.fgcolor()),
            bg: colour(cell.bgcolor()),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            reverse: cell.inverse(),
        },
        wide,
    }
}

fn colour(colour: vt100::Color) -> Color {
    match colour {
        vt100::Color::Default => Color::Default,
        vt100::Color::Idx(index) => Color::Index(index),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}
