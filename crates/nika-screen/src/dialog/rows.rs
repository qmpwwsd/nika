//! The numbered rows of a question step: the options, the text row, the separator and the chat
//! row under it.

use std::collections::BTreeSet;

use super::ask::Region;
use super::question::{description, first_word_width, label, label_of, typed};
use super::strip::used;
use super::{Button, Choice, NUMBER_MAX, Reason, TextRow};
use crate::footer::is_rule_row;
use crate::text::{js_space, one_line, trimmed};

/// A numbered row and the indented rows under it.
pub(super) struct Item<'a> {
    pub(super) at: usize,
    pub(super) focus: bool,
    pub(super) n: u8,
    body: &'a str,
    pub(super) extra: Vec<usize>,
}

/// The numbered rows down to the separator, and the chat row.
pub(super) struct Items<'a> {
    pub(super) options: Vec<Item<'a>>,
    pub(super) multi: bool,
    pub(super) chat: u8,
    pub(super) chat_focus: bool,
}

/// An option row: the pointer or a space, a space, the number, a dot, a space and the body. Any
/// number of digits matches, so that a `10.` is seen and refused instead of joining the row
/// above.
pub(super) fn option_row(row: &str) -> Option<(bool, u64, &str)> {
    let focus = row.starts_with('\u{276f}');
    let rest = row
        .strip_prefix('\u{276f}')
        .or_else(|| row.strip_prefix(' '))?
        .strip_prefix(' ')?;
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (number, rest) = rest.split_at_checked(digits)?;
    // `(.*)$` of 0.x does not cross a line separator.
    let body = rest.strip_prefix(". ").filter(|body| one_line(body))?;
    (!number.is_empty()).then_some((focus, number.parse().unwrap_or(u64::MAX), body))
}

/// A checkbox label: the text and whether the box is checked.
pub(super) fn checkbox(body: &str) -> Option<(&str, bool)> {
    let rest = body.strip_prefix('[')?;
    let checked = rest.starts_with('\u{2714}');
    let rest = rest.strip_prefix([' ', '\u{2714}'])?.strip_prefix("] ")?;
    (!rest.is_empty() && one_line(rest)).then_some((rest, checked))
}

/// The rows from the first option down to the footer.
pub(super) fn items<'a>(
    region: &Region<'a>,
    from: usize,
    bad: &mut BTreeSet<Reason>,
) -> Option<Items<'a>> {
    let (numbered, separator) = numbered(region, from, bad)?;
    let chat = chat(region, separator + 1, bad);
    // Numbered 1 to k + 1 without a gap, and the chat row after them, 9 at most.
    let count = u64::try_from(numbered.len()).ok()?;
    let in_order = numbered.iter().zip(1..).all(|(row, n)| row.0 == n);
    let Some((chat, chat_focus)) =
        chat.filter(|chat| count >= 2 && in_order && chat.0 == count + 1 && chat.0 <= NUMBER_MAX)
    else {
        bad.insert(Reason::Numbers);
        return None;
    };
    let options = numbered
        .into_iter()
        .map(|(n, mut item)| {
            item.n = u8::try_from(n).ok()?;
            Some(item)
        })
        .collect::<Option<Vec<Item<'a>>>>()?;
    let multi = checkbox(options.first()?.body).is_some();
    if options
        .iter()
        .any(|item| checkbox(item.body).is_some() != multi)
    {
        bad.insert(Reason::Layout);
        return None;
    }
    Some(Items {
        options,
        multi,
        chat: u8::try_from(chat).ok()?,
        chat_focus,
    })
}

/// The numbered rows down to the rule row that separates them from the chat row.
fn numbered<'a>(
    region: &Region<'a>,
    from: usize,
    bad: &mut BTreeSet<Reason>,
) -> Option<(Vec<(u64, Item<'a>)>, usize)> {
    let mut items: Vec<(u64, Item<'a>)> = Vec::new();
    let texts: &'a [String] = region.texts;
    for at in from..region.stop {
        let row = texts.get(at)?;
        if is_rule_row(row) {
            return Some((items, at));
        }
        if let Some((focus, n, body)) = option_row(row) {
            let item = Item {
                at,
                focus,
                n: 0,
                body,
                extra: Vec::new(),
            };
            items.push((n, item));
        } else if row.is_empty() {
            bad.insert(Reason::Layout);
        } else {
            items.last_mut()?.1.extra.push(at);
        }
    }
    bad.insert(Reason::Layout);
    None
}

/// The one row under the separator: `<n>. Chat about this`.
fn chat(region: &Region<'_>, from: usize, bad: &mut BTreeSet<Reason>) -> Option<(u64, bool)> {
    let mut chat = None;
    for row in region.texts.get(from..region.stop)? {
        if row.is_empty() {
            continue;
        }
        match option_row(row).filter(|_| chat.is_none()) {
            Some((focus, n, "Chat about this")) => chat = Some((n, focus)),
            _ => {
                bad.insert(Reason::Layout);
            }
        }
    }
    chat
}

/// An option with its description.
pub(super) fn choice(
    region: &Region<'_>,
    item: &Item<'_>,
    multi: bool,
    bad: &mut BTreeSet<Reason>,
) -> Option<Choice> {
    let (text, checked) = label_of(item.body, multi)?;
    let label = label(bad, text);
    let description = match item.extra.first() {
        None => None,
        Some(&below) => {
            // A description cannot be told from the rest of a wrapped label, except that Claude
            // wraps at cols - 1: a first word that would have fitted behind the label was not
            // wrapped.
            let word = first_word_width(region.texts.get(below)?);
            let cols = usize::from(region.screen.cols);
            if used(region.screen, item.at) + 1 + word > cols.saturating_sub(1) {
                bad.insert(Reason::Wide);
            }
            let indent = if multi { 9 } else { 5 };
            Some(description(region, &item.extra, indent, bad)?)
        }
    };
    Some(Choice {
        n: item.n,
        label,
        description,
        checked,
    })
}

/// The text row and, in a multi-select question, the button row under it.
pub(super) struct Text {
    pub(super) row: TextRow,
    pub(super) button: Option<Button>,
    pub(super) button_focus: bool,
    /// The rows of the wrapped typed text.
    pub(super) wrapped: Vec<usize>,
}

/// The multi question's button row: indent 5, the pointer in the first column when focused.
fn button_row(row: &str) -> Option<(Button, bool)> {
    let focused = row.strip_prefix("\u{276f}    ");
    match focused.or_else(|| row.strip_prefix("     "))? {
        "Next" => Some((Button::Next, focused.is_some())),
        "Submit" => Some((Button::Submit, focused.is_some())),
        _ => None,
    }
}

/// Option k + 1: its value may wrap onto indented rows.
pub(super) fn text_row(
    region: &Region<'_>,
    item: &Item<'_>,
    multi: bool,
    bad: &mut BTreeSet<Reason>,
) -> Option<Text> {
    let (text, checked) = label_of(item.body, multi)?;
    let mut wrapped = item.extra.clone();
    let button = wrapped
        .last()
        .and_then(|&at| region.texts.get(at))
        .and_then(|row| button_row(row));
    if button.is_some() {
        wrapped.pop();
    }
    if multi != button.is_some() {
        bad.insert(Reason::Numbers);
        return None;
    }
    let rows: Vec<&String> = wrapped
        .iter()
        .map(|&at| region.texts.get(at))
        .collect::<Option<_>>()?;
    // `^ {4,}\S` of 0.x.
    let indented = |row: &&String| {
        row.strip_prefix("    ")
            .and_then(|rest| rest.trim_start_matches(' ').chars().next())
            .is_some_and(|c| !js_space(c))
    };
    if !rows.iter().all(indented) {
        bad.insert(Reason::Layout);
    }
    let rest: Vec<String> = rows.iter().map(|row| trimmed(row)).collect();
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    Some(Text {
        row: TextRow {
            n: item.n,
            value: typed(bad, text, &rest, multi),
            checked,
        },
        button: button.map(|button| button.0),
        button_focus: button.is_some_and(|button| button.1),
        wrapped,
    })
}
