//! Where Claude's screen ends.
//!
//! The port of `footerEnd`, `lastNonBlank` and `promptParts` of `src/mode.js` of 0.x. Claude
//! draws a subagent list or a task list under its footer, and two dialogs above its input box;
//! every reader of "the last row" takes it from here.

mod dialog_ends;
mod lists;
mod tasks;

use nika_kernel::text::clean;

use crate::text::{js_space, one_line, trimmed};

pub(crate) use dialog_ends::ModelDialog;
pub(crate) use dialog_ends::{
    AskFooter, ask_footer, ask_footer_rows, is_plan_footer, is_rule_row, model_dialog_at,
    nudge_footer_at,
};
#[cfg(test)]
pub(crate) use dialog_ends::{ends_dialog, is_dialog_end};
pub(crate) use tasks::task_block_above;

/// A permission prompt sits within this many of the last non-blank rows.
pub(crate) const PROMPT_ROWS: usize = 15;
/// The footer of the auto-mode nudge and of the "Switch model?" question.
pub(crate) const CONFIRM_FOOTER: &str = "Enter to confirm \u{b7} Esc to cancel";
/// Both spellings of that footer: the trust dialog of Claude 2.1.357 writes it in lower case.
pub(crate) const CONFIRM_FOOTERS: [&str; 2] =
    [CONFIRM_FOOTER, "enter to confirm \u{b7} esc to cancel"];
/// A digit answers a prompt without Enter, so Claude's options are numbered 1 to 9.
const MAX_OPTIONS: usize = 9;

/// A permission prompt as its window shows it.
pub(crate) struct PromptParts {
    /// The row above option 1.
    pub(crate) question: String,
    /// The options: number and label.
    pub(crate) options: Vec<(u8, String)>,
    /// The index of option 1 in the window.
    pub(crate) first: usize,
}

/// How many rows there are up to and with the footer.
pub(crate) fn footer_end(texts: &[String]) -> usize {
    let end = block_end(texts);
    if let Some(foot) = dialog_ends::nudge_at(texts, end) {
        return foot + 1;
    }
    dialog_ends::model_at(texts, end).map_or(end, |dialog| dialog.foot + 1)
}

/// The same without the two dialogs above the input box: the rows without the subagent list or
/// the task list that hangs under the footer. The two lists are exclusive.
pub(crate) fn block_end(texts: &[String]) -> usize {
    let agents = lists::subagent_end(texts);
    if agents == texts.len() {
        tasks::task_end(texts).unwrap_or(agents)
    } else {
        agents
    }
}

/// The last `n` non-blank rows that end at the footer, oldest first.
pub(crate) fn last_non_blank(texts: &[String], n: usize) -> Vec<String> {
    let shown = texts.get(..footer_end(texts)).unwrap_or(texts);
    tail(shown, n)
}

/// The last `n` non-blank rows of `texts`, oldest first.
pub(crate) fn tail(texts: &[String], n: usize) -> Vec<String> {
    numbered_tail(texts, n)
        .into_iter()
        .map(|(_, row)| row.to_owned())
        .collect()
}

/// [`tail`] with the number of each row.
pub(crate) fn numbered_tail(texts: &[String], n: usize) -> Vec<(usize, &str)> {
    let mut rows: Vec<(usize, &str)> = texts
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, row)| !blank(row))
        .take(n)
        .map(|(at, row)| (at, row.as_str()))
        .collect();
    rows.reverse();
    rows
}

fn blank(row: &str) -> bool {
    row.chars().all(js_space)
}

/// The last non-blank row before row `end`.
fn row_above(texts: &[String], end: usize) -> Option<usize> {
    texts
        .get(..end.min(texts.len()))?
        .iter()
        .rposition(|row| !blank(row))
}

/// `digits` of at most `max` places at the start of `text`, and what follows.
fn digits(text: &str, max: usize) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, rest) = text.split_at_checked(end)?;
    (1..=max).contains(&number.len()).then_some((number, rest))
}

/// The digits that open an option row, with or without the pointer, and what follows their dot.
fn numbered(row: &str) -> Option<(&str, &str)> {
    let rest = row.trim_start_matches(js_space);
    let rest = rest
        .strip_prefix('\u{276f}')
        .map_or(rest, |rest| rest.trim_start_matches(js_space));
    let (number, rest) = digits(rest, 3)?;
    Some((number, rest.strip_prefix('.')?))
}

/// A number and a dot alone: an option with an empty label. 0.x saw its trailing spaces and
/// refused it; `Row::text` cuts them.
fn bare_number(row: &str) -> bool {
    numbered(row).is_some_and(|(_, rest)| blank(rest))
}

/// An option row of a prompt: the digits and the label.
fn option_row(row: &str) -> Option<(&str, &str)> {
    let (number, rest) = numbered(row)?;
    let label = rest.trim_start_matches(js_space);
    (label.len() < rest.len() && one_line(label)).then_some((number, label))
}

/// The label pieces of each option: its first row, then the indented rows that continue it.
fn option_pieces(rows: &[String]) -> Option<Vec<Vec<&str>>> {
    let mut parts: Vec<Vec<&str>> = Vec::new();
    for row in rows {
        if bare_number(row) {
            return None;
        }
        if let Some((number, label)) = option_row(row) {
            if parts.len() == MAX_OPTIONS || number != (parts.len() + 1).to_string() {
                return None;
            }
            parts.push(vec![label]);
        } else if row.starts_with(js_space) {
            parts.last_mut()?.push(row);
        } else {
            return None;
        }
    }
    (parts.len() >= 2).then_some(parts)
}

/// Claude's permission prompt in `window`, whose last row is `Esc to cancel`: a question ending
/// in `?` directly above option 1, and the options 1 to k without a gap.
pub(crate) fn prompt_parts(window: &[String]) -> Option<PromptParts> {
    let (hint, above) = window.split_last()?;
    if !hint
        .trim_start_matches(js_space)
        .starts_with("Esc to cancel")
    {
        return None;
    }
    let first = above
        .iter()
        .rposition(|row| option_row(row).is_some_and(|option| option.0 == "1"))?;
    let question = above.get(first.checked_sub(1)?)?.trim_matches(js_space);
    if !question.ends_with('?') {
        return None;
    }
    let mut options = Vec::new();
    for (number, pieces) in (1u8..).zip(option_pieces(above.get(first..)?)?) {
        options.push((number, clean(&pieces.join(" "), 80)?));
    }
    Some(PromptParts {
        question: clean(question, 200).unwrap_or_default(),
        options,
        first,
    })
}

/// Whether a dialog row, read trimmed, is one of `CONFIRM_FOOTERS`.
fn is_confirm(row: &str) -> bool {
    CONFIRM_FOOTERS.contains(&trimmed(row).as_str())
}

#[cfg(test)]
pub(crate) mod tests;
