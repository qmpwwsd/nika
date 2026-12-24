//! A fixture screen as the bytes that draw it, and as a terminal then shows it.

use std::fmt::Write as _;

use crate::screen::{Color, Screen, Size, Style, Wide};
use crate::term::Term;

/// The SGR sequence that sets exactly this style.
fn sgr(style: Style) -> String {
    let mut codes = vec!["0".to_owned()];
    let flags = [
        (style.bold, "1"),
        (style.dim, "2"),
        (style.italic, "3"),
        (style.underline, "4"),
        (style.reverse, "7"),
    ];
    codes.extend(flags.iter().filter(|f| f.0).map(|f| f.1.to_owned()));
    for (lead, colour) in [("38", style.fg), ("48", style.bg)] {
        match colour {
            Color::Default => {}
            Color::Index(i) => codes.push(format!("{lead};5;{i}")),
            Color::Rgb(r, g, b) => codes.push(format!("{lead};2;{r};{g};{b}")),
        }
    }
    format!("\x1b[{}m", codes.join(";"))
}

/// `expected` as the bytes that draw it: each row from column 1, cells never written skipped with
/// a cursor move, then the cursor. The terminal, not the fixture, decides how wide each text is.
pub(crate) fn drawn(expected: &Screen) -> Vec<u8> {
    let mut out = String::new();
    for (at, line) in expected.rows.iter().enumerate() {
        let _ = write!(out, "\x1b[{};1H", at + 1);
        for cell in line.cells() {
            match (cell.wide, cell.text.as_str()) {
                (Wide::Rest, _) => {}
                (_, "") => out.push_str("\x1b[C"),
                (_, text) => {
                    out.push_str(&sgr(cell.style));
                    out.push_str(text);
                }
            }
        }
    }
    let cursor = expected.cursor;
    if cursor.visible {
        let _ = write!(out, "\x1b[{};{}H", cursor.row + 1, cursor.col + 1);
    } else {
        out.push_str("\x1b[1;1H\x1b[?25l");
    }
    out.into_bytes()
}

/// `fixture` drawn on a `Term` of its width, and the screen that `Term` then shows.
pub(crate) fn through_term(fixture: &Screen) -> Screen {
    let rows = u16::try_from(fixture.rows.len().max(10)).unwrap();
    let mut term = Term::new(Size::new(fixture.cols, rows).unwrap());
    term.feed(&drawn(fixture));
    term.screen()
}
