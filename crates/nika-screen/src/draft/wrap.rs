//! The rows of the box back into the lines the user typed, and Claude's paste placeholders.

use super::ghost::Ch;
use crate::text::js_space;

fn white(c: &Ch) -> bool {
    c.text.chars().all(js_space)
}

fn width(chars: &[Ch]) -> usize {
    chars.iter().map(|c| c.width).sum()
}

fn first_word(row: &[Ch]) -> &[Ch] {
    let end = row.iter().position(white).unwrap_or(row.len());
    row.get(..end).unwrap_or_default()
}

fn last_word(row: &[Ch]) -> &[Ch] {
    let start = row.iter().rposition(white).map_or(0, |at| at + 1);
    row.get(start..).unwrap_or_default()
}

/// What stands between two rows, and the cells of the space Claude dropped from the second.
/// `None` when the break reads two ways.
fn joint(a: &[Ch], b: &[Ch], lost: usize, w: usize) -> Option<(&'static str, usize)> {
    let before = width(a) + lost;
    let both = !a.iter().all(white) && !b.iter().all(white);
    if !both || b.first().is_some_and(|c| c.text == " ") || before > w {
        return Some(("\n", 0));
    }
    let next = width(first_word(b));
    let head = b.first().map_or(0, |c| c.width);
    if before + head <= w {
        return Some((if before + 1 + next > w { " " } else { "\n" }, 0));
    }
    if width(last_word(a)) + next <= w {
        return Some((" ", usize::from(before == w)));
    }
    let narrow = a.last().is_some_and(|c| c.width < 2) && head < 2;
    let spaced = a.iter().any(|c| c.text == " ");
    (!(spaced && narrow)).then_some(("", 0))
}

/// The text of these rows in a box `w` cells wide. `None` when a break reads two ways.
pub(super) fn join(rows: &[&[Ch]], w: usize) -> Option<String> {
    let mut text = String::new();
    let mut above: Option<&[Ch]> = None;
    let mut lost = 0;
    for &row in rows {
        if let Some(a) = above {
            let (between, dropped) = joint(a, row, lost, w)?;
            text.push_str(between);
            lost = dropped;
        }
        text.extend(row.iter().map(|c| c.text.as_str()));
        above = Some(row);
    }
    Some(text)
}

/// `text` after a number of at least one digit.
fn after_digits(text: &str) -> Option<&str> {
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    (rest.len() < text.len()).then_some(rest)
}

/// What follows the number and the line count of a placeholder.
fn placeholder_end(rest: &str) -> Option<&str> {
    let rest = after_digits(rest)?;
    let counted = rest
        .strip_prefix(" +")
        .and_then(after_digits)
        .and_then(|rest| rest.strip_prefix(" lines"));
    counted.unwrap_or(rest).strip_prefix(']')
}

/// Whether the text holds a paste or image placeholder, also one broken by the box's rows.
pub(super) fn pasted(text: &str) -> bool {
    let words: Vec<&str> = text.split(js_space).filter(|w| !w.is_empty()).collect();
    let flat = words.join(" ");
    ["[Pasted text #", "[Image #"].iter().any(|open| {
        flat.match_indices(open).any(|(at, _)| {
            flat.get(at + open.len()..)
                .is_some_and(|rest| placeholder_end(rest).is_some())
        })
    })
}

/// Whether the text is one paste placeholder and nothing else.
pub(super) fn only_a_paste(text: &str) -> bool {
    text.strip_prefix("[Pasted text #")
        .and_then(placeholder_end)
        == Some("")
}
