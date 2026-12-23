//! The review step (`readReview` of 0.x): the answered pairs, the warning and the two options.

use std::collections::BTreeSet;

use super::ask::{Region, reaches_edge};
use super::question::take;
use super::shape::Shape;
use super::{
    ANSWER_MAX, Body, Focus, Pair, QUESTION_MAX, Reason, Review, Step, TABS_MAX, Tab, identity,
    strip,
};
use crate::text::{js_space, one_line, trimmed};

const TITLE: &str = "Review your answers";
const WARNING: &str = "\u{26a0} You have not answered all questions";
/// Seen only without the `Ready to submit` row.
const WARNING_NEW: &str = "\u{26a0} Some questions are unanswered";
const READY: &str = "Ready to submit your answers?";
const BAR: &str = "\u{2502} ";

/// The rows of one answered question, as they are read.
struct Raw {
    question: Vec<String>,
    answer: Vec<String>,
    /// Whether each question row starts with Claude's bar.
    bars: Vec<bool>,
    question_at: Vec<usize>,
    answer_at: Vec<usize>,
}

/// What the rows under the strip hold.
struct Rows {
    warn: bool,
    pairs: Vec<Raw>,
    /// The first option row.
    from: usize,
}

/// Reads the step; `tabs` are those of the strip.
pub(super) fn read(
    region: &Region<'_>,
    shape: &Shape,
    tabs: Vec<Tab>,
    bad: &mut BTreeSet<Reason>,
) -> Option<Step> {
    let rows = rows(region, shape.last, bad)?;
    let (submit, cancel) = options(region, rows.from, shape.last, bad)?;
    let focus = submit.then_some(1).or_else(|| cancel.then_some(2));
    let pairs = pairs(&rows.pairs, bad);
    let exempt = exempt(&rows.pairs);
    let done = tabs.iter().filter(|tab| tab.answered).count();
    if pairs.len() != done || rows.warn != (done < tabs.len()) {
        bad.insert(Reason::Layout);
    }
    if reaches_edge(region.screen, shape, region.strip..=shape.last, &exempt) {
        bad.insert(Reason::Wide);
    }
    Some(identity::signed(Step {
        sig: String::new(),
        bypass: strip::mentions(region.screen, shape, region.strip),
        top: region.strip.saturating_sub(1),
        insert: false,
        focus: focus.map(Focus::Option),
        body: Body::Review(Review {
            tabs,
            warn: rows.warn,
            pairs,
        }),
    }))
}

/// The next row from `from` that is not blank.
fn skip(texts: &[String], from: usize, last: usize) -> usize {
    let blank = |at: &usize| texts.get(*at).is_some_and(|row| trimmed(row).is_empty());
    (from..=last).find(|at| !blank(at)).unwrap_or(last + 1)
}

fn row_trimmed(texts: &[String], at: usize) -> String {
    trimmed(texts.get(at).map_or("", String::as_str))
}

/// The heading, the warning and the pairs, down to the first option row.
fn rows(region: &Region<'_>, last: usize, bad: &mut BTreeSet<Reason>) -> Option<Rows> {
    let texts = region.texts;
    let mut at = skip(texts, region.strip + 1, last);
    if at > last || row_trimmed(texts, at) != TITLE {
        bad.insert(Reason::Layout);
        return None;
    }
    at = skip(texts, at + 1, last);
    let row = if at > last {
        String::new()
    } else {
        row_trimmed(texts, at)
    };
    let new = row == WARNING_NEW;
    let warn = new || row == WARNING;
    if warn {
        at = skip(texts, at + 1, last);
    }
    let mut pairs: Vec<Raw> = Vec::new();
    let mut in_answer = false;
    let mut from = None;
    for at in at..=last {
        let text = texts.get(at)?;
        let shown = trimmed(text);
        if shown == READY {
            from = Some(at + 1);
            if new {
                bad.insert(Reason::Layout);
            }
            break;
        }
        if option(text).is_some_and(|option| option.1 == 1) {
            from = Some(at);
            break;
        }
        if !shown.is_empty() {
            pair_row(text, at, &mut pairs, &mut in_answer, bad);
        }
    }
    let mixed = |pair: &Raw| pair.bars.contains(&true) && pair.bars.contains(&false);
    if pairs.iter().any(mixed) {
        bad.insert(Reason::Layout);
    }
    let Some(from) = from else {
        bad.insert(Reason::Layout);
        return None;
    };
    Some(Rows { warn, pairs, from })
}

/// The row without Claude's bar, and whether it had one.
fn unbarred(row: &str) -> (String, bool) {
    let rest = row.trim_start_matches(' ');
    let indent = row.len() - rest.len();
    match rest.strip_prefix(BAR).filter(|text| one_line(text)) {
        Some(text) if indent <= 2 => (format!("{}{text}", " ".repeat(indent)), true),
        _ => (row.to_owned(), false),
    }
}

/// The text after `indent` spaces and the mark, when the indent is in the range.
fn marked<'a>(
    row: &'a str,
    mark: &str,
    indent: std::ops::RangeInclusive<usize>,
) -> Option<&'a str> {
    let rest = row.trim_start_matches(' ');
    indent
        .contains(&(row.len() - rest.len()))
        .then_some(rest)?
        .strip_prefix(mark)
        .filter(|text| !text.is_empty() && one_line(text))
}

/// A question, an answer, or the wrapped rest of either.
fn pair_row(
    raw: &str,
    at: usize,
    pairs: &mut Vec<Raw>,
    in_answer: &mut bool,
    bad: &mut BTreeSet<Reason>,
) {
    let (text, barred) = unbarred(raw);
    if let Some(question) = marked(&text, "\u{25cf} ", 0..=2) {
        pairs.push(Raw {
            question: vec![question.to_owned()],
            answer: Vec::new(),
            bars: vec![barred],
            question_at: vec![at],
            answer_at: Vec::new(),
        });
        *in_answer = false;
        return;
    }
    let Some(pair) = pairs.last_mut() else {
        bad.insert(Reason::Layout);
        return;
    };
    let answer = marked(&text, "\u{2192} ", 2..=6).filter(|_| !*in_answer);
    let rest = text.trim_start_matches(' ');
    let continued = text.len() - rest.len() >= 3
        && rest
            .chars()
            .next()
            .is_some_and(|c| !js_space(c) && c != '\u{25cf}' && c != '\u{2192}');
    let part = if let Some(answer) = answer {
        *in_answer = true;
        answer.to_owned()
    } else if continued {
        trimmed(&text)
    } else {
        bad.insert(Reason::Layout);
        return;
    };
    if *in_answer {
        pair.answer.push(part);
        pair.answer_at.push(at);
        // An answer row never carries the bar.
        if barred {
            bad.insert(Reason::Layout);
        }
    } else {
        pair.question.push(part);
        pair.question_at.push(at);
        pair.bars.push(barred);
    }
}

/// `(❯| ) [12]. (Submit answers|Cancel)`: the focus, the number and the label.
fn option(row: &str) -> Option<(bool, u8, &str)> {
    let focus = row.starts_with('\u{276f}');
    let rest = row
        .strip_prefix('\u{276f}')
        .or_else(|| row.strip_prefix(' '))?
        .strip_prefix(' ')?;
    let (n, label) = rest
        .strip_prefix("1. ")
        .map(|label| (1, label))
        .or_else(|| rest.strip_prefix("2. ").map(|label| (2, label)))?;
    matches!(label, "Submit answers" | "Cancel").then_some((focus, n, label))
}

/// Exactly `1. Submit answers` and `2. Cancel`; returns whether each is pointed.
fn options(
    region: &Region<'_>,
    from: usize,
    last: usize,
    bad: &mut BTreeSet<Reason>,
) -> Option<(bool, bool)> {
    let shown: Vec<_> = (from..=last)
        .filter_map(|at| region.texts.get(at))
        .filter(|row| !trimmed(row).is_empty())
        .map(|row| option(row))
        .collect();
    let [
        Some((first, 1, "Submit answers")),
        Some((second, 2, "Cancel")),
    ] = shown.as_slice()
    else {
        bad.insert(Reason::Layout);
        return None;
    };
    if *first && *second {
        bad.insert(Reason::Layout);
    }
    Some((*first, *second))
}

fn pairs(raw: &[Raw], bad: &mut BTreeSet<Reason>) -> Vec<Pair> {
    if raw.len() > TABS_MAX || raw.iter().any(|pair| pair.answer.is_empty()) {
        bad.insert(Reason::Layout);
    }
    // A row that is not the last of its text and ends in an ellipsis was shortened by Claude.
    let shortened = |rows: &[String]| {
        rows.split_last()
            .is_some_and(|(_, rest)| rest.iter().any(|row| row.ends_with('\u{2026}')))
    };
    if raw
        .iter()
        .any(|pair| shortened(&pair.question) || shortened(&pair.answer))
    {
        bad.insert(Reason::Clipped);
    }
    raw.iter()
        .map(|pair| Pair {
            question: take(bad, &pair.question.join(" "), QUESTION_MAX, true),
            answer: take(bad, &pair.answer.join(" "), ANSWER_MAX, true),
        })
        .collect()
}

/// The rows that the next row continues: as wide as the pane, they were wrapped there, not cut.
fn exempt(raw: &[Raw]) -> BTreeSet<usize> {
    let mut exempt = BTreeSet::new();
    for pair in raw {
        for (j, rows) in pair.question_at.windows(2).enumerate() {
            if let [at, next] = *rows
                && next == at + 1
                && pair.bars.get(j) == pair.bars.get(j + 1)
            {
                exempt.insert(at);
            }
        }
        for rows in pair.answer_at.windows(2) {
            if let [at, next] = *rows
                && next == at + 1
            {
                exempt.insert(at);
            }
        }
    }
    exempt
}
