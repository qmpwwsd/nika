//! The box under Claude's paste hint, which takes the mode line's place.

use super::{
    BoxMode, Draft, Unreadable, ghost, input_texts, place, refused, rules, shows_history, survey,
    wrap,
};
use crate::footer::numbered_tail;
use crate::mode::{Footer, footer_of};
use crate::prompt::permission_prompt;
use crate::screen::Screen;

/// What the hint says.
const PASTE_HINT: &str = "paste again to expand";

/// The row of the hint: the last row, when it says nothing else.
fn hint_row(texts: &[String]) -> Option<usize> {
    let (at, row) = numbered_tail(texts, 1).pop()?;
    let text = row.trim_start_matches(' ');
    let indent = row.len() - text.len();
    (indent <= 2 && text.trim_end_matches(' ') == PASTE_HINT).then_some(at)
}

/// Whether a mode line in the hint's place would still not be read: a dialog is on screen.
fn dialog_above_hint(texts: &[String], hint: usize) -> bool {
    let mut swapped = texts.to_vec();
    if let Some(row) = swapped.get_mut(hint) {
        "  \u{23f8} manual mode on".clone_into(row);
    }
    footer_of(&swapped) == Footer::Unknown
}

/// The box that holds only a paste placeholder while Claude's paste hint hides its mode line.
#[must_use]
pub fn pasted_hint_draft(screen: &Screen) -> Option<Draft> {
    if survey(screen) || permission_prompt(screen).is_some() {
        return None;
    }
    let texts = input_texts(screen);
    let hint = hint_row(&texts)?;
    let (top, bottom) = rules(&texts)?;
    let inside = usize::from(screen.cursor.row) == top + 1;
    if bottom + 1 != hint || bottom != top + 2 || !inside || dialog_above_hint(&texts, hint) {
        return None;
    }
    let (mode, body, _) = ghost::first_row(ghost::chars(screen.rows.get(top + 1)?))?;
    let body: String = body.iter().map(|c| c.text.as_str()).collect();
    if mode != BoxMode::Prompt || !wrap::only_a_paste(&body) || shows_history(texts.get(top)?) {
        return None;
    }
    let place = place(&texts, top, bottom)?;
    Some(refused(mode, place, Unreadable::Pasted))
}
