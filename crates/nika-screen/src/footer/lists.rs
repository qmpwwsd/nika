//! The list of running subagents Claude draws below its footer: one blank row, `main`, one row
//! per agent and, when more than five run, an overflow row.
//!
//! The rows are read by their fixed start, never by their text, which the model writes. The list
//! is left out only as this whole block under a mode line or a dialog's last row.

use super::dialog_ends::ends_dialog;
use super::{blank, digits};
use crate::mode::{Footer, mode_line};
use crate::text::{js_space, one_line};

/// Claude's pointer on the one row under the mouse or picked with the arrow keys.
const POINTER: char = '\u{276f}';

/// The row without its two columns of indent, or of pointer and space.
fn after_lead(row: &str) -> Option<&str> {
    row.strip_prefix("  ")
        .or_else(|| row.strip_prefix("\u{276f} "))
}

fn is_main(row: &str) -> bool {
    after_lead(row)
        .and_then(|row| row.strip_prefix("\u{23fa} main"))
        .is_some_and(blank)
}

/// The glyph, one word as the type, two spaces and something that is not a space.
fn is_agent(row: &str) -> bool {
    let Some(rest) = after_lead(row).and_then(|row| row.strip_prefix("\u{25ef} ")) else {
        return false;
    };
    let Some(end) = rest.find(js_space) else {
        return false;
    };
    end > 0
        && rest
            .get(end..)
            .and_then(|rest| rest.strip_prefix("  "))
            .map(|text| text.trim_end_matches(js_space))
            .is_some_and(|text| !text.is_empty() && one_line(text))
}

fn is_more(row: &str) -> bool {
    row.strip_prefix("  \u{2193} ")
        .and_then(|row| digits(row, usize::MAX))
        .and_then(|(_, rest)| rest.strip_prefix(" more"))
        .is_some_and(blank)
}

/// How many rows there are without the list under the footer.
pub(super) fn subagent_end(texts: &[String]) -> usize {
    cut(texts).unwrap_or(texts.len())
}

/// The number of rows above the list, when the screen ends in exactly such a block.
fn cut(texts: &[String]) -> Option<usize> {
    let shown = texts.iter().rposition(|row| !blank(row))?;
    let mut rows = texts.get(..=shown)?;
    if let Some((last, above)) = rows.split_last()
        && is_more(last)
    {
        rows = above;
    }
    let agents = rows.iter().rev().take_while(|row| is_agent(row)).count();
    let main = rows.len().checked_sub(agents + 1)?;
    let listed = rows.get(main..)?;
    let gap = main.checked_sub(1)?;
    let above = rows.get(..gap)?;
    let footer = above.last()?;
    let pointed = listed.iter().filter(|row| row.starts_with(POINTER)).count();
    let fits = agents > 0
        && is_main(listed.first()?)
        && rows.get(gap).is_some_and(|row| blank(row))
        && (mode_line(footer) != Footer::Unknown || ends_dialog(above))
        && pointed <= 1;
    fits.then_some(above.len())
}
