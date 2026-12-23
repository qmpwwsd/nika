//! A question step or the review step, from its strip to its footer (`readAsk` of 0.x).

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use super::question::{Read, take};
use super::shape::{Kind, Shape};
use super::strip::{self, Tokens};
use super::{
    Body, Button, HEADER_MAX, MIN_COLS, Question, Reason, Step, TABS_MAX, Tab, identity, question,
    review,
};
use crate::screen::Screen;
use crate::text::trimmed;

/// The rows a step is read from.
pub(super) struct Region<'a> {
    pub(super) screen: &'a Screen,
    pub(super) texts: &'a [String],
    /// The row of the strip.
    pub(super) strip: usize,
    /// The first row of the footer.
    pub(super) stop: usize,
}

/// Reads the step; `bad` collects what makes it unreadable, and the step counts only when it
/// stays empty.
pub(super) fn read(screen: &Screen, shape: &Shape, bad: &mut BTreeSet<Reason>) -> Option<Step> {
    let ask = match shape.kind {
        Kind::Ask(ask) => Some(ask),
        _ => None,
    };
    if usize::from(screen.cols) < MIN_COLS {
        bad.insert(Reason::Wide);
    } else if !strip::wrap_proven(screen, shape) {
        bad.insert(Reason::Layout);
    }
    if ask.is_some_and(|ask| ask.bad) {
        bad.insert(Reason::Layout);
    }
    let Some(at) = strip::find(&shape.texts, shape.first) else {
        bad.insert(Reason::Cut);
        return None;
    };
    let Some(tokens) = screen.rows.get(at).and_then(strip::parse) else {
        bad.insert(Reason::Layout);
        return None;
    };
    let tabs = tabs(&tokens, bad);
    let current = current(ask.is_some(), &tokens, bad);
    let region = Region {
        screen,
        texts: &shape.texts,
        strip: at,
        stop: shape.first,
    };
    let Some(ask) = ask else {
        return review::read(&region, shape, tabs, bad);
    };
    // Task 8 reads a step with a preview.
    if ask.footer.notes {
        bad.insert(Reason::Layout);
        return None;
    }
    let read = question::read(&region, bad)?;
    if unfit(ask.footer.updown, &tokens, &read) {
        bad.insert(Reason::Layout);
    }
    if reaches_edge(screen, shape, at..=shape.last, &read.exempt) {
        bad.insert(Reason::Wide);
    }
    let insert = shape
        .texts
        .get(shape.first)
        .is_some_and(|row| trimmed(row).starts_with("-- INSERT --"));
    Some(identity::signed(Step {
        sig: String::new(),
        bypass: strip::mentions(screen, shape, at),
        top: at.saturating_sub(1),
        insert,
        focus: read.focus,
        body: Body::Question(body(tabs, current.unwrap_or_default(), read)),
    }))
}

/// The current tab: the review wants the Submit token as the current one, a question one tab.
fn current(question: bool, tokens: &Tokens, bad: &mut BTreeSet<Reason>) -> Option<usize> {
    let submit = tokens.submit.is_some_and(|mark| mark.full);
    match (question, tokens.marked().as_slice()) {
        (false, []) if submit => None,
        (true, &[one]) if !submit => Some(one),
        _ => {
            bad.insert(Reason::Tab);
            None
        }
    }
}

/// Whether the footer, the strip and the button of the question disagree.
fn unfit(updown: bool, tokens: &Tokens, read: &Read) -> bool {
    let count = tokens.tabs.len();
    let one = count == 1;
    // Up and down arrows are for one question; a single tab without them has a Submit.
    let footer = if updown {
        !one
    } else {
        one && tokens.submit.is_none()
    };
    let needs_submit = (read.multi || count > 1) && tokens.submit.is_none();
    // Submit is the last tab's button, Next any other's.
    let last_tab = tokens.marked().first().is_some_and(|&at| at + 1 == count);
    let button = read.multi && (read.button == Some(Button::Submit)) != last_tab;
    footer || needs_submit || button
}

fn body(tabs: Vec<Tab>, current: usize, read: Read) -> Question {
    Question {
        tabs,
        current,
        question: read.question,
        multi: read.multi,
        options: read.options,
        text_row: Some(read.text_row),
        chat: Some(read.chat),
        button: read.button,
        preview: None,
    }
}

fn tabs(tokens: &Tokens, bad: &mut BTreeSet<Reason>) -> Vec<Tab> {
    let tabs: Vec<Tab> = tokens
        .tabs
        .iter()
        .map(|(header, answered, _)| Tab {
            header: take(bad, header, HEADER_MAX, true),
            answered: *answered,
        })
        .collect();
    let glyph = tabs.iter().any(|tab| question::has_glyph(&tab.header));
    if glyph || tabs.is_empty() || tabs.len() > TABS_MAX {
        bad.insert(Reason::Layout);
    }
    if tokens.mixed() {
        bad.insert(Reason::Tab);
    }
    tabs
}

/// `^ *c+$`: a rule of one character.
pub(super) fn ruled(row: &str, c: char) -> bool {
    let dashes = row.trim_start_matches(' ');
    !dashes.is_empty() && dashes.chars().all(|x| x == c)
}

/// Whether a row of the dialog, not exempt, fills the pane: Claude may have cut it there. Rule
/// rows are exactly as wide as the pane, and the rows of a wrapped footer may fill it.
pub(super) fn reaches_edge(
    screen: &Screen,
    shape: &Shape,
    rows: RangeInclusive<usize>,
    exempt: &BTreeSet<usize>,
) -> bool {
    let wrapped = shape.first < shape.last;
    rows.filter(|&at| !exempt.contains(&at) && (!wrapped || at < shape.first))
        .filter(|&at| {
            !shape
                .texts
                .get(at)
                .is_some_and(|row| ruled(row, '\u{2500}'))
        })
        .any(|at| strip::used(screen, at) >= usize::from(screen.cols))
}
