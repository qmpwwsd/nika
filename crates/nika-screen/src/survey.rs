//! Claude's feedback survey, read from the screen.
//!
//! The port of `surveyOf` of `src/survey.js` of 0.x. It fails closed: a survey that is not the
//! captured rating question, exactly, above an empty box, is left to the terminal and nothing is
//! typed for it. The limit on keys after a rating (`SURVEY_UNDO_MS`) is E5's.

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::{PROMPT, corpus_screens};

use serde_json::Value;

use crate::dialog::dialog;
use crate::draft::{BoxMode, DraftText, survey_box};
use crate::footer::is_rule_row;
use crate::marks::survey_shown;
use crate::prompt::{bypass_window, permission_prompt};
use crate::screen::{Cell, Row, Screen};
use crate::text::{js_space, plain, sig16};

/// The rating question: its bullet at column 0.
const RATING_QUESTION: &str = "\u{25cf} How is Claude doing this session? (optional)";
/// The items of the options row after `1: Bad`, each behind one or more spaces.
const RATING_ITEMS: [&str; 3] = ["2: Fine", "3: Good", "0: Dismiss"];
/// The follow-up question, which letters answer: always the terminal's.
const CONSENT: &str = "Can Anthropic look at your session transcript";

/// The digits of the rating question and their labels, in Claude's order.
pub const SURVEY_OPTIONS: [(u8, &str); 4] = [(1, "Bad"), (2, "Fine"), (3, "Good"), (0, "Dismiss")];

/// Why a survey is left to the terminal: the first that holds, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurveyStop {
    /// The question whether Anthropic may look at the session transcript.
    Consent,
    /// The last rows mention bypass.
    Bypass,
    /// The rows are not the captured pair, once, directly above the box.
    Unreadable,
    /// The box is not an empty prompt box with the cursor in it.
    Input,
    /// Vim normal mode: a digit there is a vim command.
    Normal,
}

/// A feedback survey on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Survey {
    /// The rating question; a digit of [`SURVEY_OPTIONS`] answers it.
    Ready {
        /// 16 hex digits over the question, the options and up to three rows above; an answer
        /// must name it.
        sig: String,
        /// The screen row of the question, from 0. Not in the `sig`.
        top: usize,
    },
    /// A survey nika does not answer.
    Terminal(SurveyStop),
}

/// The feedback survey on screen. `None` without one, or while a permission prompt or a dialog
/// is on screen. `vim_normal` is the caller's memory of vim INSERT with no mark now.
#[must_use]
pub fn survey(screen: &Screen, vim_normal: bool) -> Option<Survey> {
    let shown = plain_screen(screen);
    if !survey_shown(&shown) || permission_prompt(screen).is_some() || dialog(screen).is_some() {
        return None;
    }
    let texts: Vec<String> = shown
        .texts()
        .iter()
        .map(|row| row.trim_end_matches(js_space).to_owned())
        .collect();
    let stop = |reason| Some(Survey::Terminal(reason));
    if texts.iter().any(|row| asks_consent(row)) {
        return stop(SurveyStop::Consent);
    }
    if bypass_window(screen) {
        return stop(SurveyStop::Bypass);
    }
    let Some((question, top)) = rating_rows(&shown, &texts) else {
        return stop(SurveyStop::Unreadable);
    };
    let empty_box = survey_box(screen).is_some_and(|draft| {
        draft.text == DraftText::Empty && draft.mode == BoxMode::Prompt && draft.place.top == top
    });
    if !empty_box {
        return stop(SurveyStop::Input);
    }
    if vim_normal {
        return stop(SurveyStop::Normal);
    }
    Some(Survey::Ready {
        sig: sig_of(&texts, question),
        top: question,
    })
}

/// The screen with each no-break space read as a space, as the survey's rows are matched.
fn plain_screen(screen: &Screen) -> Screen {
    let rows = screen.rows.iter().map(|row| {
        let cells = row.cells().iter().map(|cell| Cell {
            text: plain(&cell.text),
            ..cell.clone()
        });
        Row::new(cells.collect())
    });
    Screen {
        rows: rows.collect(),
        ..screen.clone()
    }
}

/// Whether a row asks for the session transcript.
fn asks_consent(row: &str) -> bool {
    let row = row.trim_start_matches(js_space);
    let row = row
        .strip_prefix('\u{25cf}')
        .filter(|rest| rest.starts_with(js_space))
        .map_or(row, |rest| rest.trim_start_matches(js_space));
    row.strip_prefix(CONSENT)
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// The options row of the rating question, indented by exactly two.
fn is_rating_options(row: &str) -> bool {
    let rest = RATING_ITEMS
        .iter()
        .try_fold(row.strip_prefix("  1: Bad"), |rest, item| {
            let rest = rest?;
            let after = rest.trim_start_matches(' ');
            Some(
                (after.len() < rest.len())
                    .then_some(after)?
                    .strip_prefix(item),
            )
        });
    rest.flatten() == Some("")
}

/// The row of the question and of the box's top rule, when the captured pair shows exactly once
/// with one free row between it and the box.
fn rating_rows(shown: &Screen, texts: &[String]) -> Option<(usize, usize)> {
    let mut asked = texts
        .iter()
        .enumerate()
        .filter(|(_, row)| *row == RATING_QUESTION);
    let (question, _) = asked.next()?;
    if asked.next().is_some() || !is_rating_options(texts.get(question + 1)?) {
        return None;
    }
    let rows = shown.rows.iter().enumerate();
    let others = Screen {
        rows: rows
            .filter(|&(at, _)| at != question && at != question + 1)
            .map(|(_, row)| row.clone())
            .collect(),
        ..shown.clone()
    };
    if survey_shown(&others) {
        return None;
    }
    let mut rules = texts
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, row)| is_rule_row(row))
        .map(|(at, _)| at);
    let (_, top) = (rules.next()?, rules.next()?);
    (top == question + 3).then_some((question, top))
}

/// The `sig`: compact JSON of the question, the options and up to three non-blank rows above,
/// each trimmed.
fn sig_of(texts: &[String], question: usize) -> String {
    let row = |at: usize| Value::from(texts.get(at).map_or("", |row| row.trim_matches(js_space)));
    let mut above: Vec<Value> = texts
        .iter()
        .take(question)
        .map(|row| row.trim_matches(js_space))
        .filter(|row| !row.is_empty())
        .rev()
        .take(3)
        .map(Value::from)
        .collect();
    above.reverse();
    let id = Value::Array(vec![row(question), row(question + 1), Value::Array(above)]);
    sig16(id.to_string().as_bytes())
}
