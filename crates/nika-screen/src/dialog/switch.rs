//! "Switch model?" (`readSwitch` of 0.x), read exactly or not at all. It is never `Cut`: the
//! dialog is a dozen rows and nothing above its title is read.

use std::collections::BTreeSet;

use super::ask::reaches_edge;
use super::question::take;
use super::rows::option_row;
use super::shape::Shape;
use super::{Body, Focus, LABEL_MAX, MIN_COLS, PlanOption, Reason, Step, Switch, identity, strip};
use crate::footer::{CONFIRM_FOOTER, ModelDialog};
use crate::screen::Screen;
use crate::text::trimmed;

const TITLE: &str = "Switch model?";
/// The most characters of a paragraph.
const PARAGRAPH_MAX: usize = 500;

struct Item<'a> {
    focus: bool,
    n: u64,
    body: &'a str,
    /// The column of the pointer.
    column: usize,
}

/// The rows between the title and the footer.
#[derive(Default)]
struct Found<'a> {
    /// The rows of each paragraph.
    paragraphs: Vec<Vec<usize>>,
    items: Vec<Item<'a>>,
}

/// Reads the step.
pub(super) fn read(
    screen: &Screen,
    shape: &Shape,
    model: &ModelDialog,
    bad: &mut BTreeSet<Reason>,
) -> Option<Step> {
    let texts = &shape.texts;
    let stop = shape.first;
    if usize::from(screen.cols) < MIN_COLS {
        bad.insert(Reason::Wide);
    }
    title(texts, model, bad);
    let found = scan(texts, model.title + 1, stop, bad);
    check(&found, bad);
    let exempt: BTreeSet<usize> = found
        .paragraphs
        .iter()
        .flat_map(|rows| rows.split_last().map_or(&[][..], |(_, rest)| rest))
        .copied()
        .collect();
    if reaches_edge(screen, shape, model.title..=stop, &exempt) {
        bad.insert(Reason::Wide);
    }
    if !bad.is_empty() {
        return None;
    }
    let paragraphs: Vec<String> = found
        .paragraphs
        .iter()
        .map(|rows| paragraph(texts, rows, bad))
        .collect();
    let options = options(&found.items, bad);
    let mut pointed = found.items.iter().filter(|item| item.focus);
    let first = pointed.next();
    if pointed.next().is_some() {
        bad.insert(Reason::Layout);
    }
    let focus = first.and_then(|item| u8::try_from(item.n).ok());
    if !bad.is_empty() {
        return None;
    }
    Some(identity::signed(Step {
        sig: String::new(),
        bypass: strip::mentions(screen, shape, model.title),
        top: model.rule?,
        insert: false,
        focus: focus.map(Focus::Option),
        body: Body::Switch(Switch {
            title: TITLE.to_owned(),
            paragraphs: paragraphs.try_into().ok()?,
            options,
        }),
    }))
}

/// The title once, a rule right over it, a row right under it and the footer in capitals. The
/// lower-case footer was never captured on this dialog: found, never answered.
fn title(texts: &[String], model: &ModelDialog, bad: &mut BTreeSet<Reason>) {
    // Twice on the screen: the dialog is not told apart.
    let once = texts.iter().filter(|row| trimmed(row) == TITLE).count() == 1;
    // No rule right over the title: not this dialog as read, though still a dialog.
    let ruled = model.rule.is_some();
    let explained = texts
        .get(model.title + 1)
        .is_some_and(|row| !trimmed(row).is_empty());
    let captured = texts
        .get(model.foot)
        .is_some_and(|row| trimmed(row) == CONFIRM_FOOTER);
    if !(once && ruled && explained && captured) {
        bad.insert(Reason::Layout);
    }
}

/// `^( *)(❯| ) (\d+)\. (.*)$`
fn option(row: &str) -> Option<Item<'_>> {
    let rest = row.trim_start_matches(' ');
    let lead = row.len() - rest.len();
    let column = if rest.starts_with('\u{276f}') {
        lead
    } else {
        lead.checked_sub(2)?
    };
    let (focus, n, body) = option_row(row.get(column..)?)?;
    Some(Item {
        focus,
        n,
        body,
        column,
    })
}

/// Paragraphs, then the two options with no blank row between them.
fn scan<'a>(
    texts: &'a [String],
    from: usize,
    stop: usize,
    bad: &mut BTreeSet<Reason>,
) -> Found<'a> {
    let mut found = Found::default();
    let mut blank_above = true;
    for at in from..stop {
        let Some(text) = texts.get(at) else { break };
        let in_options = !found.items.is_empty();
        if trimmed(text).is_empty() {
            if found.items.len() == 1 {
                bad.insert(Reason::Layout);
            }
            blank_above = true;
            continue;
        }
        if let Some(item) = option(text) {
            if !in_options && !blank_above {
                bad.insert(Reason::Layout);
            }
            found.items.push(item);
        } else if in_options {
            // A row right under an option may be the rest of a wrapped label.
            bad.insert(if blank_above {
                Reason::Layout
            } else {
                Reason::Wide
            });
        } else {
            if blank_above {
                found.paragraphs.push(Vec::new());
            }
            if let Some(paragraph) = found.paragraphs.last_mut() {
                paragraph.push(at);
            }
            if text.trim_end().ends_with('\u{2026}') {
                bad.insert(Reason::Clipped);
            }
        }
        blank_above = false;
    }
    found
}

/// Two options numbered 1 and 2 in one column, two paragraphs.
fn check(found: &Found<'_>, bad: &mut BTreeSet<Reason>) {
    if !matches!(found.items.as_slice(), [one, two] if one.n == 1 && two.n == 2) {
        bad.insert(Reason::Numbers);
    }
    if found.paragraphs.len() != 2 {
        bad.insert(Reason::Layout);
    }
    let mut columns = found.items.iter().map(|item| item.column);
    let first = columns.next();
    if columns.any(|column| Some(column) != first) {
        bad.insert(Reason::Layout);
    }
}

fn paragraph(texts: &[String], rows: &[usize], bad: &mut BTreeSet<Reason>) -> String {
    let rows: Vec<String> = rows
        .iter()
        .filter_map(|&at| texts.get(at))
        .map(|row| trimmed(row))
        .collect();
    take(bad, &rows.join(" "), PARAGRAPH_MAX, false)
}

fn options(items: &[Item<'_>], bad: &mut BTreeSet<Reason>) -> Vec<PlanOption> {
    let options: Vec<PlanOption> = items
        .iter()
        .map(|item| PlanOption {
            n: u8::try_from(item.n).unwrap_or_default(),
            label: take(bad, item.body, LABEL_MAX, true),
            text: false,
        })
        .collect();
    let mut labels = BTreeSet::new();
    if !options.iter().all(|option| labels.insert(&option.label)) {
        bad.insert(Reason::Layout);
    }
    options
}
