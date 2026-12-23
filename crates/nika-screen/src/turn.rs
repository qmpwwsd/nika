//! Whether a turn is running in Claude's main conversation, read from the screen.
//!
//! The port of `src/turn.js` of 0.x. Background agents and shells are no running turn. A wrong
//! "running" only refuses a key, so the rules lean that way.
//!
//! The spinner row is read only whole in one row: a pane so narrow that it wraps loses that
//! marker, and the footer's hint is still read.

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::corpus_screens;

use crate::draft::survey_box;
use crate::footer::{last_non_blank, tail};
use crate::screen::Screen;
use crate::text::{js_space, plain};

/// The footer segment of a running turn.
const HINT: &str = "esc to interrupt";
/// The spinner row sits within this many non-blank rows above the box.
const SPINNER_ROWS: usize = 12;
/// The glyphs of Claude's spinner.
const SPINNER_GLYPHS: [char; 7] = [
    '\u{b7}', '*', '\u{2722}', '\u{2733}', '\u{2736}', '\u{273b}', '\u{273d}',
];

/// Whether the screen shows a running turn: the footer's interrupt hint, or a spinner row above
/// the input box. The box is [`survey_box`]'s, so a survey does not hide a spinner.
#[must_use]
pub fn turn_running(screen: &Screen) -> bool {
    let texts = screen.texts();
    footer_hint(&texts)
        || survey_box(screen).is_some_and(|draft| spinner_above(&texts, draft.place.top))
}

/// Whether one segment of `text`, split at middle dots, is exactly the interrupt hint.
fn has_hint(text: &str) -> bool {
    plain(text)
        .split('\u{b7}')
        .any(|part| part.trim_matches(js_space) == HINT)
}

/// Whether the mode line carries the interrupt hint.
pub(crate) fn footer_hint(texts: &[String]) -> bool {
    last_non_blank(texts, 1)
        .first()
        .is_some_and(|row| has_hint(row))
}

/// Whether a spinner row is among the non-blank rows right above row `top`, the box's top rule.
pub(crate) fn spinner_above(texts: &[String], top: usize) -> bool {
    texts.get(..top).is_some_and(|above| {
        tail(above, SPINNER_ROWS)
            .iter()
            .any(|row| is_spinner(&plain(row)))
    })
}

/// A spinner row: at most two spaces, a symbol, a space, a verb that ends in an ellipsis and a
/// parenthesis to the end of the row. It counts with the interrupt hint in the parenthesis, or
/// with a glyph of Claude's spinner and a capital letter.
fn is_spinner(row: &str) -> bool {
    let rest = row.trim_start_matches(' ');
    let mut chars = rest.chars();
    let (Some(symbol), Some(' '), Some(first)) = (chars.next(), chars.next(), chars.next()) else {
        return false;
    };
    if row.len() - rest.len() > 2 || symbol.is_alphanumeric() || js_space(symbol) || js_space(first)
    {
        return false;
    }
    let parts = chars
        .as_str()
        .trim_end_matches(js_space)
        .strip_suffix(')')
        .and_then(|tail| tail.rsplit_once("\u{2026} ("));
    parts.is_some_and(|(verb, inside)| {
        !verb.contains(['(', ')'])
            && !inside.contains(['(', ')'])
            && (has_hint(inside) || (SPINNER_GLYPHS.contains(&symbol) && first.is_uppercase()))
    })
}
