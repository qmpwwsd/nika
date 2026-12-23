//! The bordered box beside a preview step's options: its borders, the `N lines hidden` divider
//! and the rows inside it. Every column and width is measured in cells (decision D-30).

use nika_kernel::text::clean_block;

use super::ask::Region;
use super::strip::used;
use crate::screen::{Screen, Wide};
use crate::text::{js_space, plain};

/// The most rows a preview has (Claude's grow cap is 120 pane rows).
const ROWS_MAX: usize = 120;
/// The most UTF-16 units in one row of a preview.
const LINE_MAX: usize = 200;
/// The highest `N lines hidden` count Claude prints.
const HIDDEN_MAX: u32 = 99_999;
const FALLBACK: &str =
    "(can't show the full preview \u{b7} compare the labels and descriptions instead)";

/// The text of the cells `[from, to)` of row `at`, or `None` when a wide character straddles a
/// boundary.
fn cells(screen: &Screen, at: usize, from: usize, to: usize) -> Option<String> {
    let cells = screen.rows.get(at)?.cells();
    let cut = |col: usize| cells.get(col).is_some_and(|cell| cell.wide == Wide::Rest);
    if cut(from) || cut(to) {
        return None;
    }
    let text: String = cells
        .iter()
        .take(to)
        .skip(from)
        .filter(|cell| cell.wide != Wide::Rest)
        .map(|cell| match cell.text.as_str() {
            "" => " ",
            text => text,
        })
        .collect();
    Some(plain(&text))
}

/// Whether cell `col` of row `at` holds `c`.
fn holds(screen: &Screen, at: usize, col: usize, c: char) -> bool {
    screen
        .rows
        .get(at)
        .and_then(|row| row.cells().get(col))
        .is_some_and(|cell| cell.text.chars().eq([c]))
}

/// The column and the width of the box whose top border ends row `at`.
fn box_top(screen: &Screen, at: usize) -> Option<(usize, usize)> {
    let end = used(screen, at).checked_sub(1)?;
    if !holds(screen, at, end, '\u{2510}') {
        return None;
    }
    let mut left = end;
    while left > 0 && holds(screen, at, left - 1, '\u{2500}') {
        left -= 1;
    }
    let x = left.checked_sub(1).filter(|_| left < end)?;
    holds(screen, at, x, '\u{250c}').then_some((x, end - x + 1))
}

/// `^└─+┘$`.
fn is_box_bottom(text: &str) -> bool {
    text.strip_prefix('\u{2514}')
        .and_then(|rest| rest.strip_suffix('\u{2518}'))
        .is_some_and(|dashes| !dashes.is_empty() && dashes.chars().all(|c| c == '\u{2500}'))
}

/// The count of `^├─+ ✂ ─+ (\d{1,5}) lines? hidden ─*┤$`.
fn hidden_of(text: &str) -> Option<u32> {
    let dashes = |text: &str| {
        let rest = text.trim_start_matches('\u{2500}');
        (rest.len() < text.len()).then(|| rest.to_owned())
    };
    let rest = dashes(text.strip_prefix('\u{251c}')?)?;
    let rest = dashes(rest.strip_prefix(" \u{2702} ")?)?;
    let rest = rest.strip_prefix(' ')?;
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (number, rest) = rest.split_at_checked(digits)?;
    if !(1..=5).contains(&number.len()) {
        return None;
    }
    let rest = rest.strip_prefix(" line")?;
    let rest = rest.strip_prefix('s').unwrap_or(rest);
    let rest = rest.strip_prefix(" hidden ")?;
    (rest.trim_start_matches('\u{2500}') == "\u{2524}")
        .then(|| number.parse().ok())
        .flatten()
}

/// A row from option 1's row down: the cells left of the box's column and those from it on.
pub(super) struct Side {
    pub(super) at: usize,
    pub(super) left: String,
    right: String,
    /// The cells of `right`.
    width: usize,
}

/// The box's column and width, its rows and the row of its bottom border.
pub(super) struct Boxed {
    pub(super) x: usize,
    w: usize,
    pub(super) sides: Vec<Side>,
}

/// The rows from option 1's row that have something at or after the box's column.
pub(super) fn boxed(region: &Region<'_>, from: usize) -> Option<Boxed> {
    let screen = region.screen;
    let (x, w) = box_top(screen, from)?;
    if x + w > usize::from(screen.cols) {
        return None;
    }
    let mut sides = Vec::new();
    let mut at = from;
    while at < region.stop {
        let left = cells(screen, at, 0, x)?;
        let right = cells(screen, at, x, usize::MAX)?;
        let right = right.trim_end_matches(js_space);
        if right.is_empty() {
            break;
        }
        sides.push(Side {
            at,
            left: left.trim_end_matches(js_space).to_owned(),
            right: right.to_owned(),
            width: used(screen, at).saturating_sub(x),
        });
        at += 1;
    }
    let closed = sides
        .last()
        .is_some_and(|side| is_box_bottom(&side.right) && side.width == w);
    (sides.len() >= 3 && at < region.stop && closed).then_some(Boxed { x, w, sides })
}

/// The divider directly above the bottom border: how many of the box's rows it takes, and the
/// count. Claude wraps it over two rows at the pane width.
fn divider(mid: &[Side], w: usize) -> (usize, u32) {
    let mut last = mid.iter().rev();
    let (Some(bottom), above) = (last.next(), last.next()) else {
        return (0, 0);
    };
    if let Some(hidden) = Some(bottom)
        .filter(|side| side.width == w)
        .and_then(|side| hidden_of(&side.right))
    {
        return (1, hidden);
    }
    above
        .and_then(|above| {
            let joined = format!(
                "{} {}",
                above.right,
                bottom.right.trim_start_matches(js_space)
            );
            hidden_of(&joined)
        })
        .map_or((0, 0), |hidden| (2, hidden))
}

/// One row of the preview: the cells inside the borders and their padding.
fn line(screen: &Screen, side: &Side, x: usize, w: usize) -> Option<String> {
    let at = side.at;
    let inside = |from: usize, to: usize| cells(screen, at, from, to.max(from));
    let text = inside(x + 2, (x + w).saturating_sub(2))?;
    let bordered =
        side.right.starts_with('\u{2502}') && side.right.ends_with('\u{2502}') && side.width == w;
    let padded = inside(x + 1, x + 2)? == " "
        && inside((x + w).saturating_sub(2), (x + w).saturating_sub(1))? == " ";
    // Measured before the cut: a cut at a space would drop the rest without a word.
    let long = text.trim_end_matches(js_space).encode_utf16().count() > LINE_MAX;
    if !bordered || !padded || long {
        return None;
    }
    let text = clean_block(&text, LINE_MAX + 1).unwrap_or_default();
    (text.encode_utf16().count() <= LINE_MAX).then_some(text)
}

/// The preview's rows, the hidden count and whether Claude shows its fallback line.
pub(super) fn content(screen: &Screen, boxed: &Boxed) -> Option<(Vec<String>, u32, bool)> {
    let mid = boxed.sides.get(1..boxed.sides.len().checked_sub(1)?)?;
    let (taken, hidden) = divider(mid, boxed.w);
    let shown = mid.len().checked_sub(taken)?;
    if hidden > HIDDEN_MAX || shown > ROWS_MAX {
        return None;
    }
    let inner: Vec<String> = mid
        .iter()
        .take(shown)
        .map(|side| line(screen, side, boxed.x, boxed.w))
        .collect::<Option<_>>()?;
    let joined: Vec<&str> = inner.iter().map(|t| t.trim_matches(js_space)).collect();
    // One row, or the same line wrapped inside a narrow box.
    let fallback = joined.join(" ") == FALLBACK;
    if taken > 0 && (inner.is_empty() || fallback) {
        return None;
    }
    let rows = if fallback { Vec::new() } else { inner };
    Some((rows, hidden, fallback))
}
