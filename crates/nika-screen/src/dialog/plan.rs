//! The plan approval (`readPlan` of 0.x), read exactly or not at all.

use std::collections::BTreeSet;

use nika_kernel::text::clean;

use super::ask::{reaches_edge, ruled};
use super::question::take;
use super::rows::option_row;
use super::shape::Shape;
use super::{
    ANSWER_MAX, Body, Focus, LABEL_MAX, MIN_COLS, NUMBER_MAX, Plan, PlanOption, Reason, Step,
    TextRow, identity, strip,
};
use crate::screen::Screen;
use crate::text::{js_space, trimmed};

const READY: &str = "Ready to code?";
const INTRO: &str = "Here is Claude's plan:";
const PROMPT: &str =
    "Claude has written up a plan and is ready to execute. Would you like to proceed?";
const HINT: &str = "shift+tab to approve with this feedback";
const TEXT_LABEL: &str = "Tell Claude what to change";
/// The most rows of the plan's text on screen.
const ROWS_MAX: usize = 400;
const ROW_MAX: usize = 500;
const DASHED: char = '\u{254c}';
const PLAIN: char = '\u{2500}';

/// The rows of the plan's own parts.
struct Parts {
    /// The plan's text.
    text: std::ops::Range<usize>,
    /// The row of the prompt.
    prompt: usize,
    /// The first row under the plan's closing rule.
    top: usize,
}

struct Item<'a> {
    focus: bool,
    n: u64,
    body: &'a str,
    hint: bool,
}

/// Reads the step. A plan that is too narrow or wrapped is `Wide` and never `Cut`: more rows
/// cannot show it.
pub(super) fn read(screen: &Screen, shape: &Shape, bad: &mut BTreeSet<Reason>) -> Option<Step> {
    let texts = &shape.texts;
    let stop = shape.first;
    let readies: Vec<usize> = (0..stop).filter(|&at| row(texts, at) == READY).collect();
    let ready = *readies.last()?;
    if readies.len() != 1 {
        bad.insert(Reason::Layout);
    }
    if usize::from(screen.cols) < MIN_COLS || shape.last > stop {
        bad.insert(Reason::Wide);
    }
    if prompt_wrapped(texts, ready, stop) {
        bad.insert(Reason::Wide);
        return None;
    }
    if bad.contains(&Reason::Wide) {
        return None;
    }
    let parts = parts(texts, ready, stop, bad)?;
    let prose = prose(texts.get(parts.text.clone())?, bad);
    let items = items(texts, parts.prompt, stop, bad)?;
    let (options, text_row) = options(&items, bad);
    let focus = focus(&items, bad);
    let last = shape.last;
    if reaches_edge(screen, shape, parts.prompt..=last, &BTreeSet::new()) {
        bad.insert(Reason::Wide);
    }
    Some(identity::signed(Step {
        sig: String::new(),
        bypass: strip::mentions(screen, shape, parts.prompt),
        top: parts.top,
        insert: row(texts, stop).starts_with("-- INSERT --"),
        focus,
        body: Body::Plan(Plan {
            options,
            text_row,
            rows: prose,
        }),
    }))
}

fn row(texts: &[String], at: usize) -> String {
    trimmed(texts.get(at).map_or("", String::as_str))
}

/// Claude wrapped the prompt over two or three rows under the last plain rule above the footer.
fn prompt_wrapped(texts: &[String], ready: usize, stop: usize) -> bool {
    let rule = (ready + 1..stop)
        .rev()
        .find(|&at| texts.get(at).is_some_and(|row| ruled(row, PLAIN)));
    let Some(rule) = rule else { return false };
    // `^ {3}\S` of 0.x.
    let indented = |text: &String| {
        text.strip_prefix("   ")
            .and_then(|rest| rest.chars().next())
            .is_some_and(|c| !js_space(c))
    };
    [2, 3].into_iter().any(|k| {
        let rows = texts.get(rule + 1..rule + 1 + k);
        rule + k < stop
            && rows.is_some_and(|rows| {
                let joined: Vec<String> = rows.iter().map(|row| trimmed(row)).collect();
                rows.iter().all(indented) && joined.join(" ") == PROMPT
            })
    })
}

/// The intro, the two dashed rules around the plan and the prompt under them.
fn parts(texts: &[String], ready: usize, stop: usize, bad: &mut BTreeSet<Reason>) -> Option<Parts> {
    let next = |from: usize| {
        (from..stop)
            .find(|&at| !row(texts, at).is_empty())
            .unwrap_or(stop)
    };
    let dashed = |at: usize| texts.get(at).is_some_and(|row| ruled(row, DASHED));
    let mut at = next(ready + 1);
    if at < stop && row(texts, at) == INTRO {
        at += 1;
    } else {
        bad.insert(Reason::Layout);
    }
    at = next(at);
    if at >= stop || !dashed(at) {
        bad.insert(Reason::Cut);
        return None;
    }
    let from = at + 1;
    // The closing rule off screen: more rows can show it.
    let Some(to) = (from..stop).find(|&at| dashed(at)) else {
        bad.insert(Reason::Cut);
        return None;
    };
    let Some(prompt) = (to + 1..stop).find(|&at| row(texts, at) == PROMPT) else {
        bad.insert(Reason::Layout);
        return None;
    };
    let between: Vec<usize> = (to + 1..prompt)
        .filter(|&at| !row(texts, at).is_empty())
        .collect();
    let one_rule =
        matches!(between.as_slice(), &[at] if texts.get(at).is_some_and(|row| ruled(row, PLAIN)));
    if !one_rule {
        bad.insert(Reason::Layout);
    }
    Some(Parts {
        text: from..to,
        prompt,
        top: between.first().copied().unwrap_or(to),
    })
}

/// The plan's rows, cleaned, without the empty ones at both ends.
fn prose(rows: &[String], bad: &mut BTreeSet<Reason>) -> Vec<String> {
    let mut prose: Vec<String> = rows
        .iter()
        .map(|row| clean(row, ROW_MAX).unwrap_or_default())
        .collect();
    let end = prose.iter().rposition(|row| !row.is_empty());
    prose.truncate(end.map_or(0, |at| at + 1));
    let start = prose.iter().position(|row| !row.is_empty()).unwrap_or(0);
    prose.drain(..start);
    if prose.len() > ROWS_MAX {
        bad.insert(Reason::Layout);
    }
    prose
}

/// The options, indented 3 (spike W1-T0b of 0.x), numbered 1 to k.
fn items<'a>(
    texts: &'a [String],
    prompt: usize,
    stop: usize,
    bad: &mut BTreeSet<Reason>,
) -> Option<Vec<Item<'a>>> {
    let mut items: Vec<Item<'a>> = Vec::new();
    // Whether the row above was an option.
    let mut under_option = false;
    for text in texts.get(prompt + 1..stop)? {
        if trimmed(text).is_empty() {
            continue;
        }
        if let Some((focus, n, body)) = text.strip_prefix("   ").and_then(option_row) {
            items.push(Item {
                focus,
                n,
                body,
                hint: false,
            });
            under_option = true;
            continue;
        }
        match items.last_mut() {
            Some(item) if under_option && trimmed(text) == HINT => item.hint = true,
            // A row under an option may be the rest of a wrapped label.
            _ => {
                bad.insert(if under_option {
                    Reason::Wide
                } else {
                    Reason::Layout
                });
            }
        }
        under_option = false;
    }
    let in_order = items.iter().zip(1..).all(|(item, n)| item.n == n);
    let count = u64::try_from(items.len()).ok()?;
    if count < 2 || !in_order || count > NUMBER_MAX {
        bad.insert(Reason::Numbers);
        return None;
    }
    Some(items)
}

fn options(items: &[Item<'_>], bad: &mut BTreeSet<Reason>) -> (Vec<PlanOption>, Option<TextRow>) {
    // Only the last option is the text option.
    if items.iter().rev().skip(1).any(|item| item.hint) {
        bad.insert(Reason::Layout);
    }
    let number = |item: &Item<'_>| u8::try_from(item.n).unwrap_or_default();
    let options: Vec<PlanOption> = items
        .iter()
        .map(|item| PlanOption {
            n: number(item),
            label: if item.hint {
                TEXT_LABEL.to_owned()
            } else {
                take(bad, item.body, LABEL_MAX, true)
            },
            text: item.hint,
        })
        .collect();
    let text_row = items.last().filter(|item| item.hint).map(|item| TextRow {
        n: number(item),
        value: (item.body != TEXT_LABEL).then(|| take(bad, item.body, ANSWER_MAX, false)),
        checked: false,
    });
    let mut labels = BTreeSet::new();
    if !options.iter().all(|option| labels.insert(&option.label)) {
        bad.insert(Reason::Layout);
    }
    (options, text_row)
}

/// The pointed option; two pointers make the step unreadable.
fn focus(items: &[Item<'_>], bad: &mut BTreeSet<Reason>) -> Option<Focus> {
    let mut pointed = items.iter().filter(|item| item.focus);
    let first = pointed.next();
    if pointed.next().is_some() {
        bad.insert(Reason::Layout);
    }
    first
        .and_then(|item| u8::try_from(item.n).ok())
        .map(Focus::Option)
}
