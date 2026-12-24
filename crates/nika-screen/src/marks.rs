//! Claude's survey rows and its scroll pill.
//!
//! The port of `surveyShown`, `followUpShown` and `pillShown` of `src/mode.js` of 0.x.

use crate::screen::{Color, Row, Screen, Wide};
use crate::text::{js_space, plain};

/// The questions of the survey that end in other words.
const QUESTIONS: [&str; 4] = [
    "How well is Claude following the instructions",
    "How was Claude's recollection",
    "How was Claude\u{2019}s recollection",
    "Can Anthropic look at your session transcript",
];
/// The row Claude draws after a rating, at column 0.
const FOLLOW_UP: &str = "(Optional) Press [1] to tell us more";
/// The text colour of the scroll pill.
const PILL_FG: Color = Color::Index(231);
/// The background colour of the scroll pill.
const PILL_BG: Color = Color::Index(237);

/// Whether a row is a feedback survey question or its options row, a no-break space read as a
/// space as `survey` reads it. Any row counts: the survey's place on the screen was never
/// captured.
#[must_use]
pub fn survey_shown(screen: &Screen) -> bool {
    screen.rows.iter().map(Row::text).any(|row| {
        let row = plain(&row);
        let row = row.trim_start_matches(js_space);
        survey_question(row) || survey_options(row)
    })
}

/// Whether a row is Claude's post-rating row, where a `1` opens `/feedback`. It is no survey.
#[must_use]
pub fn follow_up_shown(screen: &Screen) -> bool {
    screen.rows.iter().any(|row| {
        let text = plain(&row.text());
        text.strip_prefix(FOLLOW_UP).is_some_and(ends_word)
    })
}

/// Whether Claude's own view is scrolled up: the alternate screen shows its pill.
#[must_use]
pub fn scrolled_up(screen: &Screen) -> bool {
    screen.alt && screen.rows.iter().any(has_pill)
}

/// Whether no letter, digit or `_` follows: the end of a word.
fn ends_word(rest: &str) -> bool {
    !rest.starts_with(is_word)
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A question row of the survey, without the spaces before it.
fn survey_question(row: &str) -> bool {
    let row = match row.strip_prefix('\u{25cf}') {
        Some(rest) if rest.starts_with(js_space) => rest.trim_start_matches(js_space),
        Some(_) => return false,
        None => row,
    };
    if let Some(rest) = row.strip_prefix("How is Claude doing this session?") {
        let tail = rest.trim_end_matches(js_space);
        return tail.is_empty()
            || (tail.starts_with(js_space) && tail.trim_start_matches(js_space) == "(optional)");
    }
    QUESTIONS
        .iter()
        .any(|question| row.strip_prefix(question).is_some_and(ends_word))
}

/// The options row of the survey, from `1: ` to `0: Dismiss`, without the spaces before it.
fn survey_options(row: &str) -> bool {
    row.strip_prefix("1: ")
        .filter(|rest| !rest.starts_with(js_space))
        .and_then(|rest| rest.trim_end_matches(js_space).strip_suffix("0: Dismiss"))
        .is_some_and(|before| !before.is_empty() && !before.ends_with(is_word))
}

/// Whether `row` holds the words of the pill with its first letter in the pill's colours.
fn has_pill(row: &Row) -> bool {
    let mut text = String::new();
    let mut starts = Vec::new();
    for cell in row.cells().iter().filter(|cell| cell.wide != Wide::Rest) {
        starts.push((text.len(), cell.style));
        text.push_str(if cell.text.is_empty() {
            " "
        } else {
            &cell.text
        });
    }
    pill_starts(&text).any(|at| {
        let cell = starts.iter().rev().find(|&&(start, _)| start <= at);
        cell.is_some_and(|&(_, style)| style.fg == PILL_FG && style.bg == PILL_BG)
    })
}

/// Where `Jump to bottom` or `N new message(s)`, N from 1 to 999, starts as whole words.
fn pill_starts(text: &str) -> impl Iterator<Item = usize> {
    let jumps = text
        .match_indices("Jump to bottom")
        .filter_map(|(at, words)| {
            let after = text.get(at + words.len()..)?;
            (starts_word(text, at) && ends_word(after)).then_some(at)
        });
    let messages = text
        .match_indices(" new message")
        .filter_map(|(at, words)| {
            let before = text.get(..at)?;
            let start = before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            let count = text.get(start..at)?;
            let after = text.get(at + words.len()..)?;
            let after = after.strip_prefix('s').unwrap_or(after);
            let counted = (1..=3).contains(&count.len()) && !count.starts_with('0');
            (counted && starts_word(text, start) && ends_word(after)).then_some(start)
        });
    jumps.chain(messages)
}

/// Whether no letter, digit or `_` stands before byte `at`.
fn starts_word(text: &str, at: usize) -> bool {
    text.get(..at)
        .is_some_and(|before| !before.ends_with(is_word))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::corpus_screens;
