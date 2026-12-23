//! Claude's task list and the lone rule row under a dialog, in the forms of Claude 2.1.325 and
//! 2.1.326, and the same list above the input box.
//!
//! A block is read bottom-up: at most one overflow row, the task rows, the header, all of one
//! version, with numbers that add up. Task rows are read by their fixed start, never by their
//! label, which the model writes. Anything else is no block, so nothing is cut.

use super::dialog_ends::{ends_dialog, is_rule};
use super::{PROMPT_ROWS, blank, digits, prompt_parts, row_above, tail};
use crate::text::{js_space, one_line, trimmed};

/// The task glyphs: in progress, open, done.
const GLYPHS: [char; 3] = ['\u{25fc}', '\u{25fb}', '\u{2714}'];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Version {
    /// 2.1.325: `<T> tasks (<D> done, <P> in progress, <O> open)`.
    V1,
    /// 2.1.326: `<D>/<T> tasks done`.
    V2,
}

/// The counts of a header or of an overflow row, in the order of `GLYPHS`.
struct Counts {
    version: Version,
    by_state: [u32; 3],
}

fn number(text: &str, max: usize) -> Option<(u32, &str)> {
    let (digits, rest) = digits(text, max)?;
    Some((digits.parse().ok()?, rest))
}

fn task_word(count: u32) -> &'static str {
    if count == 1 { "task" } else { "tasks" }
}

/// The header of 2.1.325; its numbers must add up.
fn head_v1(row: &str) -> Option<Counts> {
    let (total, rest) = number(row.strip_prefix("  ")?, 4)?;
    let (done, rest) = number(rest.strip_prefix(" tasks (")?, 4)?;
    let (next, rest) = number(rest.strip_prefix(" done, ")?, 4)?;
    let (doing, open, rest) = match rest.strip_prefix(" in progress, ") {
        Some(rest) if next > 0 => {
            let (open, rest) = number(rest, 4)?;
            (next, open, rest)
        }
        Some(_) => return None,
        None => (0, next, rest),
    };
    (rest == " open)" && total >= 1 && total == done + doing + open).then_some(Counts {
        version: Version::V1,
        by_state: [doing, open, done],
    })
}

/// The header of 2.1.326: the open count is what is left of the total.
fn head_v2(row: &str) -> Option<Counts> {
    let (done, rest) = number(row.strip_prefix("  ")?, 4)?;
    let (total, rest) = number(rest.strip_prefix('/')?, 4)?;
    let rest = rest
        .strip_prefix(' ')?
        .strip_prefix(task_word(total))?
        .strip_prefix(" done")?;
    let doing = if rest.is_empty() {
        0
    } else {
        let (doing, rest) = number(rest.strip_prefix(" \u{b7} ")?, 4)?;
        if rest != " in progress" || doing == 0 {
            return None;
        }
        doing
    };
    let open = total.checked_sub(done + doing)?;
    (total >= 1).then_some(Counts {
        version: Version::V2,
        by_state: [doing, open, done],
    })
}

/// The hidden counts of an overflow row: each part above 0, once, in the order in progress, open,
/// done, under the words of one version.
fn parts(list: &str, words: [&str; 3]) -> Option<[u32; 3]> {
    let mut hidden = [0; 3];
    let mut next = 0;
    for part in list.split(", ") {
        if part.starts_with('0') {
            return None;
        }
        let (count, rest) = number(part, 4)?;
        let word = rest.strip_prefix(' ')?;
        let state = words.iter().position(|w| *w == word)?;
        if state < next {
            return None;
        }
        next = state + 1;
        *hidden.get_mut(state)? = count;
    }
    Some(hidden)
}

fn more_v1(row: &str) -> Option<Counts> {
    let list = row.strip_prefix("   \u{2026} +")?;
    Some(Counts {
        version: Version::V1,
        by_state: parts(list, ["in progress", "pending", "completed"])?,
    })
}

fn more_v2(row: &str) -> Option<Counts> {
    let (sum, rest) = digits(row.strip_prefix("  \u{2026} +")?, 5)?;
    let (word, list) = rest.strip_prefix(' ')?.split_once(" (")?;
    let hidden = parts(list.strip_suffix(')')?, ["in progress", "open", "done"])?;
    let total: u32 = hidden.iter().sum();
    (total.to_string() == sum && word == task_word(total)).then_some(Counts {
        version: Version::V2,
        by_state: hidden,
    })
}

/// The state of a task row, as an index of `GLYPHS`.
fn task_state(row: &str) -> Option<usize> {
    let mut chars = row.strip_prefix("  ")?.chars();
    let glyph = chars.next()?;
    let label = chars.as_str().strip_prefix(' ')?;
    let first = label.chars().next()?;
    if js_space(first) || !one_line(label) {
        return None;
    }
    GLYPHS.iter().position(|g| *g == glyph)
}

/// Whether the rows shown and hidden agree with the header. With an overflow row, and always in
/// 2.1.325, they add up; a short 2.1.326 pane may show fewer rows than the header counts.
fn counts_fit(head: &Counts, shown: [u32; 3], more: Option<&Counts>) -> bool {
    let hidden = more.map_or([0; 3], |more| more.by_state);
    let exact = more.is_some() || head.version == Version::V1;
    shown
        .into_iter()
        .zip(hidden)
        .zip(head.by_state)
        .all(|((shown, hidden), counted)| {
            if exact {
                shown + hidden == counted
            } else {
                shown <= counted
            }
        })
}

/// The header row of the task block whose last row is `texts[last]`.
fn block_head(texts: &[String], last: usize) -> Option<usize> {
    let text = |at: usize| {
        texts
            .get(at)
            .map_or("", |row| row.trim_end_matches(js_space))
    };
    texts.get(last)?;
    let more = more_v1(text(last)).or_else(|| more_v2(text(last)));
    let mut end = last + usize::from(more.is_none());
    let mut shown = [0u32; 3];
    let mut rows = 0;
    while let Some(state) = end.checked_sub(1).and_then(|at| task_state(text(at))) {
        *shown.get_mut(state)? += 1;
        rows += 1;
        end -= 1;
    }
    let at = end.checked_sub(1)?;
    let head = head_v1(text(at)).or_else(|| head_v2(text(at)))?;
    if let Some(more) = &more
        && (more.version != head.version || rows == 0)
    {
        return None;
    }
    let listed = rows > 0 || more.is_some();
    (!listed || counts_fit(&head, shown, more.as_ref())).then_some(at)
}

/// Whether a block or a lone rule row may hang under the last of these rows: the last row of a
/// dialog, or the footer of a permission prompt that parses.
fn is_anchor(rows: &[String]) -> bool {
    let cancel = |row: &String| trimmed(row).starts_with("Esc to cancel");
    ends_dialog(rows)
        || (rows.last().is_some_and(cancel) && prompt_parts(&tail(rows, PROMPT_ROWS)).is_some())
}

/// The number of rows up to `at` when they end in an anchor.
fn anchored(texts: &[String], at: usize) -> Option<usize> {
    is_anchor(texts.get(..=at)?).then_some(at + 1)
}

/// How many rows there are up to the dialog or the prompt, when the screen ends in what Claude
/// draws under it: blank rows, then a lone rule row, or the block (under a rule row and exactly
/// one blank row in a named session, under at least one blank row in an unnamed one).
pub(super) fn task_end(texts: &[String]) -> Option<usize> {
    let last = row_above(texts, texts.len())?;
    if is_rule(texts, last) {
        return anchored(texts, row_above(texts, last)?);
    }
    let head = block_head(texts, last)?;
    let above = row_above(texts, head)?;
    let blanks = head - 1 - above;
    if blanks == 0 {
        return None;
    }
    if !is_rule(texts, above) {
        return anchored(texts, above);
    }
    if blanks != 1 {
        return None;
    }
    anchored(texts, row_above(texts, above)?)
}

/// The header row of the task block above the input box whose top rule is `texts[top]`: exactly
/// one blank row between the block and the rule.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the mirror of E4.2 keeps the block above the input box still"
    )
)]
pub(crate) fn task_block_above(texts: &[String], top: usize) -> Option<usize> {
    if !is_rule(texts, top) || !blank(texts.get(top.checked_sub(1)?)?) {
        return None;
    }
    block_head(texts, top.checked_sub(2)?)
}
