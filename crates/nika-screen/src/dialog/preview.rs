//! A question step with a preview (`readPreview`, `notesOpen` of 0.x): the options at column 0
//! with a bordered box beside them, a `Notes:` row, a rule, an unnumbered `Chat about this` row
//! and the footer. The box itself is read in `preview_box`.

use std::collections::BTreeSet;
use std::fmt;

use super::ask::{Region, Shown};
use super::preview_box::{Boxed, boxed, content};
use super::question::{check_labels, has_glyph, head, label, label_of, take};
use super::rows::{checkbox, option_row};
use super::shape::{Kind, Shape, shape_of};
use super::strip::footer_text;
use super::{Choice, Focus, QUESTION_MAX, Question, Reason, Tab};
use crate::footer::is_rule_row;
use crate::screen::Screen;
use crate::text::trimmed;

/// The most options: a digit never answers here.
const OPTIONS_MAX: usize = 7;
/// The most characters of a note.
const NOTE_MAX: usize = 300;
/// The cells the open, empty notes field takes from the `Notes:` column:
/// `Notes: Add notes on this design…`.
const NOTES_OPEN: usize = 32;
const NOTES_HINT: &str = "press n to add notes";
const NOTES_PLACEHOLDER: &str = "Add notes on this design\u{2026}";
const EDITOR_HINT: &str = "ctrl+g to edit in ";

/// The preview of a question step: the box beside the options and the Notes row.
#[derive(Clone, PartialEq, Eq)]
pub struct Preview {
    /// The box's rows as drawn, the spaces at the end cut. Empty for the fallback line.
    pub rows: Vec<String>,
    /// The `N lines hidden` count of the divider; 0 without one.
    pub hidden: u32,
    /// Claude shows its own line instead of the text.
    pub fallback: bool,
    /// The note: `None` shows the hint, empty is the open, empty field.
    pub note: Option<String>,
    /// Claude's open notes field would still end before the pane's last cell.
    pub note_room: bool,
    /// 16 hex digits over the `sig`, the focus, the rows, the hidden count, the fallback and
    /// the note.
    pub view: String,
}

/// `rows` and `note` hold what the screen shows and what the user typed: never printed.
impl fmt::Debug for Preview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Preview")
            .field("hidden", &self.hidden)
            .field("fallback", &self.fallback)
            .field("noted", &self.note.is_some())
            .field("note_room", &self.note_room)
            .field("view", &self.view)
            .finish_non_exhaustive()
    }
}

/// Whether the footer offers Claude's editor: on a preview step, the notes field is open.
fn editing(shape: &Shape) -> bool {
    footer_text(shape).contains(EDITOR_HINT)
}

/// Whether a question step with a preview shows Claude's notes field open. It reads the footer
/// only, so it holds for a step that cannot be read whole too.
#[must_use]
pub fn notes_open(screen: &Screen) -> bool {
    shape_of(screen).is_some_and(|shape| {
        matches!(shape.kind, Kind::Ask(ask) if ask.footer.notes) && editing(&shape)
    })
}

/// An option row left of, or below, the box.
struct Item<'a> {
    focus: bool,
    n: u64,
    body: &'a str,
}

fn item(row: &str) -> Option<Item<'_>> {
    option_row(row).map(|(focus, n, body)| Item { focus, n, body })
}

/// The numbered rows beside the box and, when every box row holds one, below it; and the last
/// row of the box or of the options.
fn options<'a>(
    region: &Region<'a>,
    boxed: &'a Boxed,
    bad: &mut BTreeSet<Reason>,
) -> Option<(Vec<Item<'a>>, usize)> {
    let mut items: Vec<Item<'a>> = boxed
        .sides
        .iter()
        .map_while(|side| item(&side.left))
        .collect();
    // A row beside the box that is no option: a description, a wrapped label.
    if boxed
        .sides
        .iter()
        .skip(items.len())
        .any(|s| !s.left.is_empty())
    {
        bad.insert(Reason::Layout);
    }
    let mut end = boxed.sides.last()?.at;
    if items.len() == boxed.sides.len() {
        let texts: &'a [String] = region.texts;
        for at in end + 1..region.stop {
            let Some(found) = texts.get(at).and_then(|row| item(row)) else {
                break;
            };
            items.push(found);
            end = at;
        }
    }
    if items.len() < 2 || items.iter().zip(1..).any(|(item, n)| item.n != n) {
        bad.insert(Reason::Numbers);
        return None;
    }
    if items.len() > OPTIONS_MAX {
        bad.insert(Reason::Layout);
        return None;
    }
    Some((items, end))
}

/// The rows under the box: a blank row, the `Notes:` row and its wrapped rows, a blank row, a
/// rule, the Chat row, a blank row and the footer.
struct Tail {
    note_rows: Vec<usize>,
    chat_focus: bool,
}

fn tail(region: &Region<'_>, end: usize, x: usize) -> Option<Tail> {
    let row = |at: usize| region.texts.get(at).map(String::as_str);
    let blank = |at: usize| row(at).is_some_and(|row| trimmed(row).is_empty());
    let notes = end + 1;
    let start = format!("{}Notes:", " ".repeat(x));
    if notes >= region.stop || !blank(notes) || !row(notes + 1)?.starts_with(&start) {
        return None;
    }
    let mut note_rows = vec![notes + 1];
    let mut at = notes + 2;
    let indent = " ".repeat(x + 7);
    while at < region.stop && !blank(at) {
        let next = row(at)?.strip_prefix(&indent)?;
        if next.starts_with(' ') {
            return None;
        }
        note_rows.push(at);
        at += 1;
    }
    let closed =
        at + 4 == region.stop && row(at + 1).is_some_and(is_rule_row) && blank(region.stop - 1);
    let chat = row(at + 2)?;
    let chat_focus = chat.starts_with('\u{276f}');
    let rest = chat
        .strip_prefix('\u{276f}')
        .or_else(|| chat.strip_prefix(' '))?;
    (closed && rest == " Chat about this").then_some(Tail {
        note_rows,
        chat_focus,
    })
}

/// The note, `None` while Claude's hint shows. The hint is the closed field and the
/// placeholder the open, empty one; anything else that disagrees with the footer is `layout`.
fn note(
    region: &Region<'_>,
    note_rows: &[usize],
    x: usize,
    editing: bool,
    bad: &mut BTreeSet<Reason>,
) -> Option<Note> {
    let (first, wrapped) = note_rows.split_first()?;
    let start = format!("{}Notes:", " ".repeat(x));
    let mut parts = vec![trimmed(region.texts.get(*first)?.strip_prefix(&start)?)];
    for &at in wrapped {
        parts.push(trimmed(region.texts.get(at)?));
    }
    let text = trimmed(&parts.join(" "));
    match text.as_str() {
        NOTES_HINT => (!editing).then_some(Note(None)),
        NOTES_PLACEHOLDER => editing.then(|| Note(Some(String::new()))),
        _ => Some(Note(Some(take(bad, &text, NOTE_MAX, false)))),
    }
}

/// What the Notes row says: `None` while Claude's hint shows.
struct Note(Option<String>);

fn choices(items: &[Item<'_>], bad: &mut BTreeSet<Reason>) -> Vec<Choice> {
    let choices: Vec<Choice> = items
        .iter()
        .filter_map(|item| {
            let n = u8::try_from(item.n).ok()?;
            let boxed = checkbox(item.body).is_some();
            if boxed {
                bad.insert(Reason::Layout);
            }
            let (text, checked) = if boxed {
                ("", false)
            } else {
                label_of(item.body, false)?
            };
            let label = if boxed {
                String::new()
            } else {
                label(bad, text)
            };
            Some(Choice {
                n,
                label,
                description: None,
                checked,
            })
        })
        .collect();
    check_labels(&choices, bad);
    choices
}

/// The pointer: `Chat about this` wins over the option that keeps its own.
fn focus(items: &[Item<'_>], chat: bool, bad: &mut BTreeSet<Reason>) -> Option<Focus> {
    let marked: Vec<u64> = items.iter().filter(|i| i.focus).map(|i| i.n).collect();
    let &[one] = marked.as_slice() else {
        bad.insert(Reason::Layout);
        return None;
    };
    if chat {
        return Some(Focus::Chat);
    }
    u8::try_from(one).ok().map(Focus::Option)
}

/// The rows that may fill the pane: every row of the box (its right border is there), a
/// question row and a Notes row with another of the same below.
fn exempt(question: &[usize], boxed: &Boxed, note_rows: &[usize]) -> BTreeSet<usize> {
    let mut out: BTreeSet<usize> = boxed.sides.iter().map(|side| side.at).collect();
    out.extend(question.windows(2).filter_map(|pair| match pair {
        &[first, second] if second == first + 1 => Some(first),
        _ => None,
    }));
    out.extend(note_rows.iter().take(note_rows.len().saturating_sub(1)));
    out
}

/// Reads the step; `bad` collects what makes it unreadable. Its `view` is empty until the step
/// has its `sig`.
pub(super) fn read(
    region: &Region<'_>,
    shape: &Shape,
    tabs: Vec<Tab>,
    current: usize,
    bad: &mut BTreeSet<Reason>,
) -> Option<Shown> {
    let head = head(region, bad)?;
    let broken = |bad: &mut BTreeSet<Reason>| {
        bad.insert(Reason::Layout);
    };
    let Some(boxed) = boxed(region, head.next) else {
        broken(bad);
        return None;
    };
    let (items, end) = options(region, &boxed, bad)?;
    let found = content(region.screen, &boxed).zip(tail(region, end, boxed.x));
    let Some(((rows, hidden, fallback), tail)) = found else {
        broken(bad);
        return None;
    };
    let Some(Note(note)) = note(region, &tail.note_rows, boxed.x, editing(shape), bad) else {
        broken(bad);
        return None;
    };
    let options = choices(&items, bad);
    let focus = focus(&items, tail.chat_focus, bad);
    let question = take(bad, &head.text, QUESTION_MAX, true);
    if has_glyph(&question) {
        bad.insert(Reason::Layout);
    }
    let preview = Preview {
        rows,
        hidden,
        fallback,
        note,
        note_room: boxed.x + NOTES_OPEN < usize::from(region.screen.cols),
        view: String::new(),
    };
    Some(Shown {
        question: Question {
            tabs,
            current,
            question,
            multi: false,
            options,
            text_row: None,
            chat: None,
            button: None,
            preview: Some(preview),
        },
        focus,
        exempt: exempt(&head.rows, &boxed, &tail.note_rows),
    })
}
