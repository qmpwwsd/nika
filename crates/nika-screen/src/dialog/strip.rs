//! The strip of tabs: where it is, what it holds, and `stripOf` of 0.x.

use nika_kernel::text::clean;

use super::shape::{Kind, Shape, shape_of};
use super::{HEADER_MAX, MIN_COLS, SPAN_MAX, TABS_MAX, Tab};
use crate::footer::is_rule_row;
use crate::prompt::bypass_window;
use crate::screen::{Color, Row, Screen, Wide};
use crate::text::{js_space, mentions_bypass, trimmed, width};

const GLYPHS: [char; 3] = ['\u{2610}', '\u{2612}', '\u{2714}'];

/// Where the question dialog stands in its strip.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent facts of the screen, as 0.x's stripOf returns them"
)]
pub struct Strip {
    /// The tabs.
    pub tabs: Vec<Tab>,
    /// The index of the current tab; the number of tabs on the review.
    pub current: usize,
    /// The dialog mentions bypass.
    pub bypass: bool,
    /// The footer starts with the vim INSERT marker.
    pub insert: bool,
    /// The focus is on an input row, where Right and Left do not move.
    pub input: bool,
    /// The step has a preview.
    pub notes: bool,
    /// Claude's notes field is open.
    pub editing: bool,
}

/// A token of the strip and how it is marked as the current one.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    /// Every cell of it is marked.
    pub(super) full: bool,
    /// Only some are.
    pub(super) mixed: bool,
}

/// The strip row as it parses.
pub(super) struct Tokens {
    /// Header, answered, mark.
    pub(super) tabs: Vec<(String, bool, Mark)>,
    pub(super) submit: Option<Mark>,
}

impl Tokens {
    pub(super) fn mixed(&self) -> bool {
        self.tabs.iter().any(|tab| tab.2.mixed) || self.submit.is_some_and(|mark| mark.mixed)
    }

    pub(super) fn marked(&self) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.2.full)
            .map(|(at, _)| at)
            .collect()
    }
}

/// The characters of a row, each with whether it carries a background or reverse video.
fn characters(row: &Row) -> Vec<(char, bool)> {
    let mut out = Vec::new();
    for cell in row.cells() {
        if cell.wide == Wide::Rest {
            continue;
        }
        let mark = cell.style.bg != Color::Default || cell.style.reverse;
        if cell.text.is_empty() {
            out.push((' ', mark));
        }
        out.extend(
            cell.text
                .chars()
                .map(|c| (if c == '\u{a0}' { ' ' } else { c }, mark)),
        );
    }
    out
}

/// The part between the arrows.
fn core(mut all: &[(char, bool)]) -> &[(char, bool)] {
    let skip = |rows: &mut &[(char, bool)]| {
        while let [(' ', _), rest @ ..] = rows {
            *rows = rest;
        }
    };
    let trim = |rows: &mut &[(char, bool)]| {
        while let [rest @ .., (' ', _)] = rows {
            *rows = rest;
        }
    };
    skip(&mut all);
    if let [('\u{2190}', _), rest @ ..] = all {
        all = rest;
        skip(&mut all);
    }
    trim(&mut all);
    if let [rest @ .., ('\u{2192}', _)] = all {
        all = rest;
        trim(&mut all);
    }
    all
}

/// Where each token starts: a box or the check mark, a space and a word, after a space.
fn starts(core: &[(char, bool)]) -> Vec<usize> {
    let at = |i: usize| core.get(i).map(|cell| cell.0);
    (0..core.len())
        .filter(|&p| {
            at(p).is_some_and(|c| GLYPHS.contains(&c))
                && at(p + 1) == Some(' ')
                && at(p + 2).is_some_and(|c| !js_space(c))
                && (p == 0 || at(p - 1) == Some(' '))
        })
        .collect()
}

fn mark_of(cells: &[(char, bool)]) -> Mark {
    let mut inked = cells.iter().filter(|cell| cell.0 != ' ').peekable();
    let any = inked.peek().is_some();
    let (mut all, mut some) = (true, false);
    for cell in inked {
        all &= cell.1;
        some |= cell.1;
    }
    let full = any && all;
    Mark {
        full,
        mixed: some && !full,
    }
}

/// The strip row: tokens ` <box> <header> ` and an optional `Submit` token, with or without
/// brackets, between arrows. `None` when it is not exactly that.
pub(super) fn parse(row: &Row) -> Option<Tokens> {
    let all = characters(row);
    let core = core(&all);
    let starts = starts(core);
    if starts.first() != Some(&0) || starts.len() > TABS_MAX + 1 {
        return None;
    }
    let mut tokens = Tokens {
        tabs: Vec::new(),
        submit: None,
    };
    // The token before `Submit` ended with ` [`, and how many spaces followed the last tab.
    let (mut opened, mut gap) = (false, None);
    for (n, &from) in starts.iter().enumerate() {
        let next = starts.get(n + 1).copied();
        let segment = core.get(from..next.unwrap_or(core.len()))?;
        let text: String = segment.iter().map(|cell| cell.0).collect();
        let spaces = text.chars().count() - text.trim_end_matches(js_space).chars().count();
        let after: String = text.chars().skip(2).collect();
        let mut rest = after.trim_end_matches(js_space);
        let bracket = next.and_then(|at| core.get(at)).map(|cell| cell.0) == Some('\u{2714}');
        let open = bracket && rest.ends_with(" [");
        if open {
            rest = rest.strip_suffix(" [")?.trim_end_matches(js_space);
        }
        let check = text.starts_with('\u{2714}');
        let close = check && rest == "Submit ]";
        if close {
            rest = "Submit";
        }
        let mark = mark_of(segment.get(..2 + rest.chars().count())?);
        if check {
            // Brackets come in pairs.
            if rest != "Submit" || next.is_some() || opened != close {
                return None;
            }
            tokens.submit = Some(mark);
        } else {
            opened = open;
            // Tab tokens sit two apart.
            if gap.is_some_and(|gap| gap < 2) {
                return None;
            }
            gap = Some(spaces);
            let answered = text.starts_with('\u{2612}');
            tokens.tabs.push((rest.to_owned(), answered, mark));
        }
    }
    Some(tokens)
}

/// Whether the row looks like a strip: at most two spaces, an optional arrow, a token.
pub(super) fn looks_like(row: &str) -> bool {
    let rest = row.trim_start_matches(' ');
    if row.len() - rest.len() > 2 {
        return false;
    }
    let rest = rest.strip_prefix('\u{2190}').map_or(rest, |after| {
        let token = after.trim_start_matches(' ');
        if token.len() < after.len() {
            token
        } else {
            rest
        }
    });
    let mut chars = rest.chars();
    chars.next().is_some_and(|c| GLYPHS.contains(&c)) && chars.next() == Some(' ')
}

/// The nearest row above `stop` that looks like a strip and has a rule row right above it.
pub(super) fn find(texts: &[String], stop: usize) -> Option<usize> {
    (1..stop)
        .rev()
        .take_while(|x| stop - x <= SPAN_MAX)
        .find(|&x| {
            texts.get(x).is_some_and(|row| looks_like(row))
                && texts.get(x - 1).is_some_and(|row| is_rule_row(row))
        })
}

/// Whether a footer of several rows is one Claude wrapped: each row but the last was too full
/// to take the next row's first word.
pub(super) fn wrap_proven(screen: &Screen, shape: &Shape) -> bool {
    (shape.first..shape.last).all(|at| {
        let next = shape.texts.get(at + 1).map(|row| trimmed(row));
        let word = next.as_deref().and_then(|row| row.split(' ').next());
        let limit = usize::from(screen.cols).saturating_sub(1);
        used(screen, at) + 1 + width(word.unwrap_or_default()) > limit
    })
}

/// The cells of the row up to its last character (decision D-30).
pub(super) fn used(screen: &Screen, at: usize) -> usize {
    let blank = |text: &str| text.chars().all(js_space);
    screen.rows.get(at).map_or(0, |row| {
        row.cells()
            .iter()
            .rposition(|cell| cell.wide == Wide::Rest || !blank(&cell.text))
            .map_or(0, |last| last + 1)
    })
}

/// The footer's rows as one text.
pub(super) fn footer_text(shape: &Shape) -> String {
    let rows: Vec<String> = (shape.first..=shape.last)
        .filter_map(|at| shape.texts.get(at))
        .map(|row| trimmed(row))
        .collect();
    rows.join(" ")
}

/// Whether the dialog, from its strip down, or the last rows of the screen mention bypass.
pub(super) fn mentions(screen: &Screen, shape: &Shape, strip: usize) -> bool {
    let region = shape.texts.get(strip..=shape.last).unwrap_or_default();
    mentions_bypass(&region.join(" ")) || bypass_window(screen)
}

/// The headers, or `None` when one is empty, too long or holds a checkbox glyph. A header
/// Claude shortened still counts: moving between steps needs the place, not the content.
fn headers(tokens: &Tokens) -> Option<Vec<Tab>> {
    tokens
        .tabs
        .iter()
        .map(|(header, answered, _)| {
            let header = clean(header, HEADER_MAX + 1)?;
            let fits = header.encode_utf16().count() <= HEADER_MAX && !header.contains(GLYPHS);
            fits.then_some(Tab {
                header,
                answered: *answered,
            })
        })
        .collect()
}

/// The strip of tabs and the step the dialog stands on, read also when the step itself is
/// unreadable. `None` without a strip to move on.
#[must_use]
pub fn strip(screen: &Screen) -> Option<Strip> {
    let shape = shape_of(screen)?;
    let ask = match shape.kind {
        Kind::Ask(ask) => Some(ask),
        Kind::Review => None,
        _ => return None,
    };
    let narrow = usize::from(screen.cols) < MIN_COLS;
    if narrow || ask.is_some_and(|ask| ask.bad) || !wrap_proven(screen, &shape) {
        return None;
    }
    let at = find(&shape.texts, shape.first)?;
    let tokens = parse(screen.rows.get(at)?)?;
    if !(2..=TABS_MAX).contains(&tokens.tabs.len()) || tokens.mixed() {
        return None;
    }
    let tabs = headers(&tokens)?;
    let marked = tokens.marked();
    let submit = tokens.submit.is_some_and(|mark| mark.full);
    let current = match (ask, marked.as_slice()) {
        (None, []) if submit => tabs.len(),
        // Up and down arrows with no tab hint: a form of one question.
        (Some(ask), &[one]) if !submit && (!ask.footer.updown || ask.footer.switch) => one,
        _ => return None,
    };
    let footer = footer_text(&shape);
    // On a step with a preview the editor hint means the notes field is open, not a text row.
    let notes = ask.is_some_and(|ask| ask.footer.notes);
    let editor = footer.contains("ctrl+g to edit in ");
    Some(Strip {
        current,
        bypass: mentions(screen, &shape, at),
        insert: footer.starts_with("-- INSERT --"),
        input: !notes && editor,
        notes,
        editing: notes && editor,
        tabs,
    })
}
