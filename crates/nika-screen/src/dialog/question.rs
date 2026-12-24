//! The current question tab, from the strip down to the footer (`readQuestion` of 0.x).

use std::collections::BTreeSet;

use nika_kernel::text::clean;

use super::ask::Region;
use super::rows::{Items, items};
use super::strip;
use super::{
    ANSWER_MAX, Button, Choice, DESC_MAX, Focus, LABEL_MAX, QUESTION_MAX, Reason, TextRow,
};
use crate::footer::is_rule_row;
use crate::text::{js_space, trimmed, width};

/// Claude draws it, dim, in front of every row of a wide or multi-line question.
const BAR: &str = "\u{2502} ";
const PLACEHOLDERS: [&str; 3] = ["Type something.", "Type something", "Chat about this"];

/// What the rows of a question step hold.
pub(super) struct Read {
    pub(super) question: String,
    pub(super) multi: bool,
    pub(super) options: Vec<Choice>,
    pub(super) text_row: TextRow,
    pub(super) chat: u8,
    pub(super) button: Option<Button>,
    pub(super) focus: Option<Focus>,
    /// The rows that may fill the pane: the next row continues them.
    pub(super) exempt: BTreeSet<usize>,
}

pub(super) fn has_glyph(text: &str) -> bool {
    text.contains(['\u{2610}', '\u{2612}', '\u{2714}'])
}

/// `clean` with a cap. Empty or too long adds `layout`; a text that ends in an ellipsis was
/// shortened by Claude and adds `clipped`.
pub(super) fn take(bad: &mut BTreeSet<Reason>, text: &str, max: usize, ellipsis: bool) -> String {
    let Some(clean) = clean(text, max + 1).filter(|t| t.encode_utf16().count() <= max) else {
        bad.insert(Reason::Layout);
        return String::new();
    };
    if ellipsis && clean.ends_with('\u{2026}') {
        bad.insert(Reason::Clipped);
    }
    clean
}

/// The question's rows: its text, their indexes and the first option row.
pub(super) struct Head {
    pub(super) text: String,
    pub(super) rows: Vec<usize>,
    pub(super) next: usize,
}

/// The rows from the strip down to the first option row.
pub(super) fn head(region: &Region<'_>, bad: &mut BTreeSet<Reason>) -> Option<Head> {
    let (mut texts, mut rows) = (Vec::new(), Vec::new());
    let mut at = region.strip + 1;
    while at < region.stop {
        let row = region.texts.get(at)?;
        if super::rows::option_row(row).is_some() {
            break;
        }
        let text = trimmed(row);
        if !text.is_empty() {
            texts.push(text);
            rows.push(at);
        }
        // A rule or a strip inside the question could be taken for the real one.
        if is_rule_row(row) || strip::looks_like(row) {
            bad.insert(Reason::Layout);
        }
        at += 1;
    }
    if at >= region.stop {
        bad.insert(Reason::Numbers);
        return None;
    }
    if texts.is_empty() {
        bad.insert(Reason::Layout);
    }
    let before_last = texts.len().saturating_sub(1);
    if texts
        .iter()
        .take(before_last)
        .any(|t| t.ends_with('\u{2026}'))
    {
        bad.insert(Reason::Clipped);
    }
    // Every row of the question carries the bar, or none does.
    let barred = rows
        .iter()
        .filter(|&&x| region.texts.get(x).is_some_and(|row| row.starts_with(BAR)))
        .count();
    if barred > 0 && barred < rows.len() {
        bad.insert(Reason::Layout);
    }
    if barred > 0 && barred == rows.len() {
        texts = texts
            .iter()
            .map(|t| t.strip_prefix(BAR).unwrap_or(t).to_owned())
            .collect();
    }
    Some(Head {
        text: texts.join(" "),
        rows,
        next: at,
    })
}

/// Reads the question, its options, the text row and the chat row.
pub(super) fn read(region: &Region<'_>, bad: &mut BTreeSet<Reason>) -> Option<Read> {
    let head = head(region, bad)?;
    let items = items(region, head.next, bad)?;
    let multi = items.multi;
    let (options, last) = items.options.split_at_checked(items.options.len() - 1)?;
    let tail = last.first()?;
    let choices: Vec<Choice> = options
        .iter()
        .map(|item| super::rows::choice(region, item, multi, bad))
        .collect::<Option<_>>()?;
    let text = super::rows::text_row(region, tail, multi, bad)?;
    check_labels(&choices, bad);
    let focus = focus(&items, text.button_focus, bad);
    let mut exempt = exempt(&head.rows, options);
    exempt.insert(tail.at);
    exempt.extend(text.wrapped);
    let question = take(bad, &head.text, QUESTION_MAX, true);
    if has_glyph(&question) {
        bad.insert(Reason::Layout);
    }
    Some(Read {
        question,
        multi,
        options: choices,
        text_row: text.row,
        chat: items.chat,
        button: text.button,
        focus,
        exempt,
    })
}

pub(super) fn check_labels(options: &[Choice], bad: &mut BTreeSet<Reason>) {
    let mut seen = BTreeSet::new();
    let unfit = options.iter().any(|choice| {
        !seen.insert(choice.label.as_str()) || PLACEHOLDERS.contains(&choice.label.as_str())
    });
    if unfit {
        bad.insert(Reason::Layout);
    }
}

/// The row with the pointer; more than one is a shape nika does not read.
fn focus(items: &Items<'_>, button: bool, bad: &mut BTreeSet<Reason>) -> Option<Focus> {
    let mut marks: Vec<Focus> = items
        .options
        .iter()
        .filter(|item| item.focus)
        .map(|item| Focus::Option(item.n))
        .collect();
    if items.chat_focus {
        marks.push(Focus::Option(items.chat));
    }
    if button {
        marks.push(Focus::Button);
    }
    if marks.len() > 1 {
        bad.insert(Reason::Layout);
        return None;
    }
    marks.first().copied()
}

/// A question row with another question row right below it, and a description row with another
/// row of the same description below it, were wrapped there and not cut.
fn exempt(question: &[usize], options: &[super::rows::Item<'_>]) -> BTreeSet<usize> {
    let continued = |rows: &[usize]| -> Vec<usize> {
        rows.windows(2)
            .filter_map(|pair| match pair {
                &[first, second] if second == first + 1 => Some(first),
                _ => None,
            })
            .collect()
    };
    let mut out: BTreeSet<usize> = continued(question).into_iter().collect();
    for item in options {
        out.extend(continued(&item.extra));
    }
    out
}

/// The terminal cells of the first word of a row.
pub(super) fn first_word_width(row: &str) -> usize {
    width(
        row.trim_matches(js_space)
            .split(' ')
            .next()
            .unwrap_or_default(),
    )
}

/// The description of an option: its indented rows.
pub(super) fn description(
    region: &Region<'_>,
    rows: &[usize],
    indent: usize,
    bad: &mut BTreeSet<Reason>,
) -> Option<String> {
    let texts: Vec<&String> = rows
        .iter()
        .map(|&at| region.texts.get(at))
        .collect::<Option<_>>()?;
    let margin = " ".repeat(indent);
    let indented = |row: &&String| {
        row.strip_prefix(&margin)
            .is_some_and(|rest| !rest.starts_with(' '))
    };
    if !texts.iter().all(indented) {
        bad.insert(Reason::Layout);
    }
    let joined: Vec<String> = texts.iter().map(|row| trimmed(row)).collect();
    Some(take(bad, &joined.join(" "), DESC_MAX, false))
}

/// The label of an option without its checkbox or its answered tick, whether the box is
/// checked, and whether the tick is there.
pub(super) fn label_of(body: &str, multi: bool) -> Option<(&str, bool)> {
    if multi {
        return super::rows::checkbox(body);
    }
    let ticked = body.strip_suffix(" \u{2714}");
    Some((ticked.unwrap_or(body), ticked.is_some()))
}

/// A label, cleaned and capped, which may hold no checkbox glyph.
pub(super) fn label(bad: &mut BTreeSet<Reason>, text: &str) -> String {
    let label = take(bad, text, LABEL_MAX, true);
    if has_glyph(&label) {
        bad.insert(Reason::Layout);
    }
    label
}

/// The typed text, `None` while the placeholder shows.
pub(super) fn typed(
    bad: &mut BTreeSet<Reason>,
    text: &str,
    rest: &[&str],
    multi: bool,
) -> Option<String> {
    let placeholder = if multi {
        "Type something"
    } else {
        "Type something."
    };
    if rest.is_empty() && text == placeholder {
        return None;
    }
    let mut parts = vec![text];
    parts.extend(rest);
    Some(take(bad, &parts.join(" "), ANSWER_MAX, false))
}
