//! What is typed in Claude's input box.
//!
//! The port of the reader of `src/draft.js` of 0.x. It fails closed: there is no box unless the
//! footer can be read, no prompt or dialog is on screen and the cursor is inside the box. A
//! wrong box would mean typing into a question.

mod ghost;
mod hint;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::corpus_screens;
mod types;
mod wrap;

pub use hint::pasted_hint_draft;
pub use types::{BoxMode, Draft, DraftText, InputBox, Squashed, Unreadable};

use nika_kernel::text::clean;

use crate::footer::{is_rule_row, numbered_tail, task_block_above};
use crate::marks::{follow_up_shown, survey_shown};
use crate::mode::{Footer, footer_of};
use crate::prompt::permission_prompt;
use crate::screen::Screen;
use crate::text::{js_space, plain, sig16};

/// A box of this many rows may have rows off screen.
const TALL: usize = 14;
/// The most characters of a suggestion.
const SUGGESTION: usize = 200;
/// Claude's placeholder while messages wait.
const QUEUED: &str = "Press up to edit queued messages";

/// A box that was found: its draft, and what it holds when its rows were split.
struct Found {
    draft: Draft,
    squashed: Option<Squashed>,
}

/// The rows of the screen with the no-break spaces of the last non-blank row made plain, as
/// `boxInput` of 0.x. The two dialogs above the box are found from a mode line in that row, so
/// every gate must read it this way.
fn input_texts(screen: &Screen) -> Vec<String> {
    let mut texts = screen.texts();
    let last = numbered_tail(&texts, 1).pop().map(|(at, _)| at);
    if let Some(row) = last.and_then(|at| texts.get_mut(at)) {
        *row = plain(row);
    }
    texts
}

fn survey(screen: &Screen) -> bool {
    survey_shown(screen) || follow_up_shown(screen)
}

/// The input box; `None` when there is none to type into.
#[must_use]
pub fn draft(screen: &Screen) -> Option<Draft> {
    if survey(screen) {
        return None;
    }
    survey_box(screen)
}

/// The same box also while the survey or the row after a rating takes the digits.
#[must_use]
pub fn survey_box(screen: &Screen) -> Option<Draft> {
    read_box(screen).map(|found| found.draft)
}

/// The box's typed text with every white space removed, and whether it shows text of Claude,
/// also for a draft that cannot be read back as typed. `None` without a box, or when its rows
/// cannot be told apart.
#[must_use]
pub fn squashed(screen: &Screen) -> Option<Squashed> {
    if survey(screen) {
        return None;
    }
    read_box(screen)?.squashed
}

/// The rules of the box: the last two rule rows, with a row between them.
fn rules(texts: &[String]) -> Option<(usize, usize)> {
    let mut rows = texts
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, row)| is_rule_row(row.trim_end_matches(js_space)))
        .map(|(at, _)| at);
    let bottom = rows.next()?;
    let top = rows.next()?;
    (bottom >= top + 2).then_some((top, bottom))
}

/// Whether `label` is what the top rule says while the box shows the history: `History n/m`.
fn is_history_label(label: &str) -> bool {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    label
        .strip_prefix("History")
        .filter(|rest| rest.starts_with(js_space))
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(n, m)| {
            number(n.trim_matches(js_space)) && number(m.trim_start_matches(js_space))
        })
}

/// Whether the top rule carries the history's label.
fn shows_history(top: &str) -> bool {
    let rule = '\u{2500}';
    let rest = top.trim_end_matches(js_space).trim_start_matches(rule);
    let label = rest
        .strip_prefix(' ')
        .and_then(|rest| rest.trim_end_matches(rule).strip_suffix(' '));
    label.is_some_and(is_history_label)
}

/// The box with its place, mode and rows, behind every gate.
struct Frame {
    place: InputBox,
    mode: BoxMode,
    history: bool,
    caret: ghost::Caret,
    /// The column the text of the first row starts at.
    start: usize,
    /// The rows of the box without glyph and indent; `None` for a row of no known shape.
    rows: Vec<Option<Vec<ghost::Ch>>>,
}

fn place(texts: &[String], top: usize, bottom: usize) -> Option<InputBox> {
    Some(InputBox {
        top,
        bottom,
        tasks: task_block_above(texts.get(..=top)?, top),
    })
}

fn frame(screen: &Screen, texts: &[String]) -> Option<Frame> {
    let (top, bottom) = rules(texts)?;
    let row = usize::from(screen.cursor.row);
    if row <= top || row >= bottom {
        return None;
    }
    let mut shown = screen.rows.get(top + 1..bottom)?.iter().map(ghost::chars);
    let (mode, first, start) = ghost::first_row(shown.next()?)?;
    let footer = footer_of(texts);
    let known =
        matches!(footer, Footer::Mode(_)) || (mode, footer) == (BoxMode::Bash, Footer::Shell);
    if !known || permission_prompt(screen).is_some() {
        return None;
    }
    let mut rows = vec![Some(first)];
    rows.extend(shown.map(ghost::next_row));
    Some(Frame {
        place: place(texts, top, bottom)?,
        mode,
        history: shows_history(texts.get(top)?),
        caret: ghost::Caret {
            row: row - top - 1,
            col: usize::from(screen.cursor.col),
        },
        start,
        rows,
    })
}

fn refused(mode: BoxMode, place: InputBox, why: Unreadable) -> Draft {
    Draft {
        text: DraftText::Unreadable(why),
        mode,
        sig: None,
        place,
        cursor_at_end: false,
        suggestion: None,
        queued: false,
        ghost: false,
    }
}

/// The text width of the box: the pane's, or the bottom rule's on a screen that has none.
fn text_width(screen: &Screen, texts: &[String], bottom: usize) -> usize {
    let cols = usize::from(screen.cols);
    let usable = if cols > 4 {
        cols
    } else {
        texts
            .get(bottom)
            .map_or(0, |row| row.trim_end().chars().count())
    };
    usable.saturating_sub(4).max(1)
}

fn read_box(screen: &Screen) -> Option<Found> {
    let texts = input_texts(screen);
    let frame = frame(screen, &texts)?;
    let width = text_width(screen, &texts, frame.place.bottom);
    let (mode, place) = (frame.mode, frame.place);
    let refuse = |why| {
        Some(Found {
            draft: refused(mode, place, why),
            squashed: None,
        })
    };
    if frame.history {
        return refuse(Unreadable::History);
    }
    let (count, start) = (frame.rows.len(), frame.start);
    let rows: Option<Vec<_>> = frame.rows.into_iter().collect();
    let Some((parts, has_real)) = rows.and_then(|rows| ghost::split(rows, frame.caret, start))
    else {
        return refuse(Unreadable::Layout);
    };
    if count >= TALL {
        return refuse(Unreadable::Tall);
    }
    let squashed = Squashed {
        text: parts
            .iter()
            .flat_map(|part| part.real.iter())
            .flat_map(|c| c.text.chars())
            .filter(|&c| !js_space(c))
            .collect(),
        ghost: parts.iter().any(|part| part.ghost),
    };
    let caret = (frame.caret.row + 1 == count).then_some(frame.caret.col);
    let draft = read_parts(&parts, has_real, width, caret).map_or_else(
        |why| refused(mode, place, why),
        |read| read.into_draft(mode, place),
    );
    Some(Found {
        draft,
        squashed: Some(squashed),
    })
}

/// What a readable box says.
struct Read {
    text: String,
    faint: String,
    cursor_at_end: bool,
    ghost: bool,
}

/// The rows of a box as one text. `caret` is the cursor's column when it is on the last row.
fn read_parts(
    parts: &[ghost::Part],
    has_real: bool,
    width: usize,
    caret: Option<usize>,
) -> Result<Read, Unreadable> {
    let bodies: Vec<&[ghost::Ch]> = parts
        .iter()
        .enumerate()
        .filter(|(i, part)| {
            *i == 0 || has_real || !part.ghost || !part.typed().trim_matches(js_space).is_empty()
        })
        .map(|(_, part)| part.real.as_slice())
        .collect();
    let text = wrap::join(&bodies, width).ok_or(Unreadable::Layout)?;
    let faint: Vec<&str> = parts
        .iter()
        .map(|part| part.faint.as_str())
        .filter(|faint| !faint.is_empty())
        .collect();
    let faint = faint.join(" ");
    if wrap::pasted(&text) || wrap::pasted(&faint) {
        return Err(Unreadable::Pasted);
    }
    let end = parts.last().map(|part| part.end);
    if caret.zip(end).is_some_and(|(col, end)| col > end) {
        return Err(Unreadable::Trailing);
    }
    let empty = bodies.len() == 1 && text.trim_matches(js_space).is_empty();
    Ok(Read {
        text: if empty { String::new() } else { text },
        faint,
        cursor_at_end: caret.is_some() && caret == end,
        ghost: parts.iter().any(|part| part.ghost),
    })
}

impl Read {
    fn into_draft(self, mode: BoxMode, place: InputBox) -> Draft {
        let empty = self.text.is_empty();
        let shown = clean(&self.faint, SUGGESTION).filter(|_| empty);
        let queued = shown.as_deref() == Some(QUEUED);
        let name = match mode {
            BoxMode::Prompt => "prompt",
            BoxMode::Bash => "bash",
        };
        let state = if empty { "empty" } else { "text" };
        let sig = sig16(format!("{state}\n{name}\n{}", self.text).as_bytes());
        Draft {
            text: if empty {
                DraftText::Empty
            } else {
                DraftText::Text(self.text)
            },
            mode,
            sig: Some(sig),
            place,
            cursor_at_end: self.cursor_at_end,
            suggestion: shown.filter(|text| !queued && !text.starts_with("Try \"")),
            queued,
            ghost: self.ghost,
        }
    }
}
