//! The cells of the box rows, and which of them Claude wrote and the user did not.

use super::BoxMode;
use crate::screen::{Color, Row, Style, Wide};

/// The colour of Claude's argument hint.
const HINT: Color = Color::Index(246);

/// One character of a box row.
pub(super) struct Ch {
    /// The terminal column it starts at.
    pub(super) col: usize,
    /// The character and its combining marks; a no-break space reads as a space.
    pub(super) text: String,
    /// The columns it takes.
    pub(super) width: usize,
    style: Style,
    /// The column its run of one style starts at.
    run: usize,
    no_break: bool,
}

/// The characters of a row, a cell never written being a space.
pub(super) fn chars(row: &Row) -> Vec<Ch> {
    let mut run: Option<(Style, usize)> = None;
    row.cells()
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.wide != Wide::Rest)
        .map(|(col, cell)| {
            let style = cell.style;
            let start = run.filter(|(s, _)| *s == style).map_or(col, |(_, at)| at);
            run = Some((style, start));
            let no_break = cell.text == "\u{a0}";
            let text = if cell.text.is_empty() || no_break {
                " "
            } else {
                &cell.text
            };
            Ch {
                col,
                text: text.to_owned(),
                width: if cell.wide == Wide::Lead { 2 } else { 1 },
                style,
                run: start,
                no_break,
            }
        })
        .collect()
}

fn space(c: &Ch) -> bool {
    c.text == " "
}

/// The row without the spaces at its end.
fn unpad(mut row: Vec<Ch>) -> Vec<Ch> {
    let end = row.iter().rposition(|c| !space(c)).map_or(0, |at| at + 1);
    row.truncate(end);
    row
}

/// The mode and the text of the box's first row: the glyph after at most two spaces, then a
/// no-break space as Claude draws it, or nothing but padding. The number is the column the text
/// starts at, two after the glyph.
pub(super) fn first_row(mut row: Vec<Ch>) -> Option<(BoxMode, Vec<Ch>, usize)> {
    let at = row.iter().take(2).take_while(|c| space(c)).count();
    let mode = match row.get(at)?.text.as_str() {
        "\u{276f}" => BoxMode::Prompt,
        "!" => BoxMode::Bash,
        _ => return None,
    };
    let rest = row.get(at + 1..)?;
    let typed = rest.first().is_some_and(|c| !c.no_break) && !rest.iter().all(space);
    if typed {
        return None;
    }
    let body = row.split_off((at + 2).min(row.len()));
    Some((mode, unpad(body), at + 2))
}

/// The text of a later row: two spaces before it, or nothing but spaces. `None` for any other.
pub(super) fn next_row(mut row: Vec<Ch>) -> Option<Vec<Ch>> {
    if row.len() >= 2 && row.iter().take(2).all(space) {
        return Some(unpad(row.split_off(2)));
    }
    row.iter().all(space).then(Vec::new)
}

/// What a character is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Typed,
    /// Claude's own dim text, or its cursor over the first character of it.
    Faint,
    /// The argument hint at or after the cursor.
    Hint,
}

/// The cursor as the box rows see it.
#[derive(Clone, Copy)]
pub(super) struct Caret {
    /// The row of the box it is on, from 0.
    pub(super) row: usize,
    /// Its column.
    pub(super) col: usize,
}

fn marks(row: &[Ch], first: bool, caret: Option<Caret>) -> Vec<Mark> {
    let mut shown = row.iter().filter(|c| !space(c));
    let cursor_on_ghost = shown
        .next()
        .filter(|c| first && c.style.reverse && !c.style.dim)
        .filter(|_| {
            let mut rest = shown.peekable();
            rest.peek().is_some() && rest.all(|c| c.style.dim)
        })
        .map(|c| c.col);
    row.iter()
        .map(|c| {
            if c.style.dim || cursor_on_ghost == Some(c.col) {
                Mark::Faint
            } else if c.style.fg == HINT && caret.is_some_and(|at| c.run >= at.col) {
                Mark::Hint
            } else {
                Mark::Typed
            }
        })
        .collect()
}

/// One row of the box, split into what the user typed and what Claude showed.
#[derive(Default)]
pub(super) struct Part {
    /// The typed characters.
    pub(super) real: Vec<Ch>,
    /// The dim text.
    pub(super) faint: String,
    /// Whether any of it is Claude's.
    pub(super) ghost: bool,
    /// The column after the typed text.
    pub(super) end: usize,
}

impl Part {
    pub(super) fn typed(&self) -> String {
        self.real.iter().map(|c| c.text.as_str()).collect()
    }
}

/// Whether the dim text next to typed text is one completion that starts at the cursor.
fn trailing_completion(rows: &[Vec<Ch>], caret: Caret) -> bool {
    let mut dim = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.iter().any(|c| c.style.dim));
    let Some((at, row)) = dim.next() else {
        return true;
    };
    if dim.next().is_some() || at != caret.row {
        return false;
    }
    let mut tail = row.iter().skip_while(|c| !c.style.dim).peekable();
    tail.peek().is_some_and(|c| c.col == caret.col) && tail.all(|c| c.style.dim)
}

/// The rows split. `None` when dim text stands where no ghost text of Claude can.
/// `start` is the column the text of the first row starts at; later rows start at column 2.
pub(super) fn split(rows: Vec<Vec<Ch>>, caret: Caret, start: usize) -> Option<(Vec<Part>, bool)> {
    let marked: Vec<Vec<Mark>> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| marks(row, i == 0, (i == caret.row).then_some(caret)))
        .collect();
    let has_real = rows.iter().zip(&marked).any(|(row, marks)| {
        row.iter()
            .zip(marks)
            .any(|(c, &mark)| mark == Mark::Typed && !space(c))
    });
    if has_real && !trailing_completion(&rows, caret) {
        return None;
    }
    let parts = rows
        .into_iter()
        .zip(marked)
        .enumerate()
        .map(|(i, (row, marks))| {
            let mut part = Part {
                end: if i == 0 { start } else { 2 },
                ..Part::default()
            };
            for (c, mark) in row.into_iter().zip(marks) {
                part.ghost |= mark != Mark::Typed;
                match mark {
                    Mark::Faint => part.faint.push_str(&c.text),
                    Mark::Hint => {}
                    Mark::Typed => {
                        part.end = c.col + c.width;
                        part.real.push(c);
                    }
                }
            }
            part
        })
        .collect();
    Some((parts, has_real))
}
