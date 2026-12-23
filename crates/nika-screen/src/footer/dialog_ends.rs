//! The rows that mark a dialog: the footers that end one, the rule rows of the input box, and
//! the two dialogs Claude draws above that box.

use super::{blank, block_end, is_confirm, row_above};
use crate::mode::{Footer, mode_line};
use crate::text::{js_space, one_line, plain, trimmed};

/// The auto-mode nudge: its title is at most this many non-blank rows above its footer.
const NUDGE_SPAN: usize = 8;
/// "Switch model?": the same for its title, which a narrow pane pushes further up.
const MODEL_SPAN: usize = 24;
/// At most this many rows of a user's status line between the box and the mode line.
const STATUS_ROWS: usize = 3;
const RULE: char = '\u{2500}';

/// The "Switch model?" question.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 7 of E4.1 reads the question")
)]
pub(crate) struct ModelDialog {
    /// The row of its footer.
    pub(crate) foot: usize,
    /// The row of its title.
    pub(crate) title: usize,
    /// The rule row right above the title. `None`: the dialog is there but not readable, which
    /// is never the same as no dialog.
    pub(crate) rule: Option<usize>,
}

/// The hints of a question step's footer.
#[derive(Clone, Copy)]
pub(crate) struct AskFooter {
    /// The navigation hint is the up and down arrows, not `Tab/Arrow keys`.
    pub(crate) updown: bool,
    /// It offers `n to add notes`.
    pub(crate) notes: bool,
    /// It offers `Tab to switch questions`.
    pub(crate) switch: bool,
}

/// The footer of a question step: navigation hint, hints of a preview step, editor hint and
/// `Esc to cancel`, in that order.
pub(crate) fn ask_footer(text: &str) -> Option<AskFooter> {
    let rest = text.strip_prefix("-- INSERT -- \u{b7} ").unwrap_or(text);
    let rest = rest.strip_prefix("Enter to select \u{b7} ")?;
    let arrows = rest.strip_prefix("\u{2191}/\u{2193}");
    let updown = arrows.is_some();
    let rest = arrows
        .or_else(|| rest.strip_prefix("Tab/Arrow keys"))?
        .strip_prefix(" to navigate")?;
    let after = rest.strip_prefix(" \u{b7} n to add notes");
    let notes = after.is_some();
    let rest = after.unwrap_or(rest);
    let after = rest.strip_prefix(" \u{b7} Tab to switch questions");
    let switch = after.is_some();
    let rest = after.unwrap_or(rest);
    let rest = rest.strip_suffix(" \u{b7} Esc to cancel").unwrap_or(rest);
    let editor = |name: &str| {
        !name.is_empty()
            && !name
                .chars()
                .any(|c| c == '\u{b7}' || ('\u{2500}'..='\u{257f}').contains(&c))
    };
    let ends = rest.is_empty()
        || rest
            .strip_prefix(" \u{b7} ctrl+g to edit in ")
            .is_some_and(editor);
    ends.then_some(AskFooter {
        updown,
        notes,
        switch,
    })
}

/// The footer of a plan approval: the editor hint and the plan file's path.
pub(crate) fn is_plan_footer(text: &str) -> bool {
    text.strip_prefix("ctrl+g to edit in ")
        .and_then(|rest| rest.split_once('\u{b7}'))
        .is_some_and(|(name, path)| {
            name.strip_suffix(' ').is_some_and(|name| !name.is_empty())
                && path
                    .strip_prefix(' ')
                    .is_some_and(|path| !path.is_empty() && one_line(path))
        })
}

/// Whether the row alone is the last row of a question step, of the review step or of a plan
/// approval. `Esc to cancel` alone, the permission prompt's, is not.
pub(crate) fn is_dialog_end(text: &str) -> bool {
    let text = trimmed(text);
    let review = text.strip_prefix("\u{276f} ").unwrap_or(&text) == "2. Cancel";
    review || ask_footer(&text).is_some() || is_plan_footer(&text)
}

/// How many rows the question footer that ends at `texts[last]` takes: 1 to 3 rows from column 0
/// under a blank row, which read as one footer; else 0.
pub(crate) fn ask_footer_rows(texts: &[String], last: usize) -> usize {
    if last >= texts.len() {
        return 0;
    }
    let at_start =
        |row: &String| !blank(row) && trimmed(row) == plain(row).trim_end_matches(js_space);
    for n in 1..=3 {
        let Some(rows) = (last + 1)
            .checked_sub(n)
            .and_then(|at| texts.get(at..=last))
        else {
            return 0;
        };
        if !rows.iter().all(at_start) {
            return 0;
        }
        let above = last.checked_sub(n).and_then(|at| texts.get(at));
        let joined: Vec<String> = rows.iter().map(|row| trimmed(row)).collect();
        if above.is_none_or(|row| blank(row)) && ask_footer(&joined.join(" ")).is_some() {
            return n;
        }
    }
    0
}

/// Whether the last of these rows is the last row of a dialog, alone or as the end of a wrapped
/// question footer.
pub(crate) fn ends_dialog(rows: &[String]) -> bool {
    rows.last()
        .is_some_and(|row| is_dialog_end(row) || ask_footer_rows(rows, rows.len() - 1) > 0)
}

/// A rule row of the input box: two or more dashes, plain, or labelled with the session name.
pub(crate) fn is_rule_row(text: &str) -> bool {
    if !text.starts_with("\u{2500}\u{2500}") {
        return false;
    }
    let rest = text.trim_start_matches(RULE);
    rest.is_empty() || rule_label(rest).is_some_and(is_label)
}

/// The label in what follows the first dashes: a space, the label, a space and dashes.
fn rule_label(rest: &str) -> Option<&str> {
    let rest = rest.strip_prefix(' ')?;
    let head = rest.trim_end_matches(RULE);
    if head.len() == rest.len() {
        return None;
    }
    head.strip_suffix(' ')
}

/// 1 to 80 characters, no dash, no control character and no space at either end.
fn is_label(label: &str) -> bool {
    (1..=80).contains(&label.chars().count())
        && !label.chars().any(|c| c == RULE || c.is_control())
        && !label.starts_with(js_space)
        && !label.ends_with(js_space)
}

/// A rule row at column 0: a draft line of dashes has two spaces before it.
pub(super) fn is_rule(texts: &[String], at: usize) -> bool {
    texts
        .get(at)
        .is_some_and(|row| is_rule_row(row.trim_end_matches(js_space)))
}

/// The rule above "Switch model?": all of one of two characters, never a mix.
fn is_dialog_rule(row: &str) -> bool {
    let row = trimmed(row);
    [RULE, '\u{2594}']
        .into_iter()
        .any(|c| row.chars().count() >= 2 && row.chars().all(|x| x == c))
}

/// The footer of a dialog drawn above the input box. From the screen's last row, which must be a
/// mode line: over a status line, over the box between its rules, to the dialog's footer.
fn footer_above_box(texts: &[String], end: usize) -> Option<usize> {
    let mode = row_above(texts, end)?;
    if mode_line(texts.get(mode)?) == Footer::Unknown {
        return None;
    }
    let mut at = row_above(texts, mode)?;
    for _ in 0..STATUS_ROWS {
        if is_rule(texts, at) {
            break;
        }
        at = row_above(texts, at)?;
    }
    if !is_rule(texts, at) {
        return None;
    }
    let top = (0..at).rev().find(|&x| is_rule(texts, x))?;
    let foot = row_above(texts, top)?;
    is_confirm(texts.get(foot)?).then_some(foot)
}

/// The footer of a dialog that replaces the input box: the last row of all.
fn footer_last_row(texts: &[String], end: usize) -> Option<usize> {
    row_above(texts, end).filter(|&at| texts.get(at).is_some_and(|row| is_confirm(row)))
}

/// The row that reads `title`, the nearest within `span` non-blank rows above `foot`.
fn title_above(texts: &[String], foot: usize, title: &str, span: usize) -> Option<usize> {
    texts
        .get(..foot)?
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, row)| !blank(row))
        .take(span)
        .find(|(_, row)| trimmed(row) == title)
        .map(|(at, _)| at)
}

/// The nudge's footer when the screen's block ends before row `end`.
pub(super) fn nudge_at(texts: &[String], end: usize) -> Option<usize> {
    let foot = footer_above_box(texts, end)?;
    let title = "Teach auto mode about your environment?";
    title_above(texts, foot, title, NUDGE_SPAN).map(|_| foot)
}

/// "Switch model?" when the screen's block ends before row `end`.
pub(super) fn model_at(texts: &[String], end: usize) -> Option<ModelDialog> {
    let foot = footer_above_box(texts, end).or_else(|| footer_last_row(texts, end))?;
    let title = title_above(texts, foot, "Switch model?", MODEL_SPAN)?;
    let rule =
        row_above(texts, title).filter(|&at| texts.get(at).is_some_and(|row| is_dialog_rule(row)));
    Some(ModelDialog { foot, title, rule })
}

/// The footer row of the auto-mode nudge, a dialog whose footer is not the last row.
pub(crate) fn nudge_footer_at(texts: &[String]) -> Option<usize> {
    nudge_at(texts, block_end(texts))
}

/// The "Switch model?" question, drawn above the input box or in its place.
pub(crate) fn model_dialog_at(texts: &[String]) -> Option<ModelDialog> {
    model_at(texts, block_end(texts))
}
