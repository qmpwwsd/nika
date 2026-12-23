//! Dialogs that Claude shows before its first hook: trust this folder, external imports.
//!
//! No capture of them exists, so no title is matched (decision D-36): the answer says only
//! "needs you", and it never answers. The rows wait for the live check LC-1.

use crate::dialog::dialog;
use crate::draft::draft;
use crate::footer::{CONFIRM_FOOTER, tail};
use crate::prompt::permission_prompt;
use crate::screen::Screen;
use crate::text::{js_space, plain, trimmed};

/// The non-blank rows above the footer that are searched for the pointer.
const ABOVE: usize = 12;

/// Whether a dialog without a reader of its own waits for the user: the last non-blank row is
/// Claude's confirm footer, one of the 12 non-blank rows above it starts with the pointer, and
/// no other reader knows the screen.
#[must_use]
pub fn confirm_shown(screen: &Screen) -> bool {
    let window = tail(&screen.texts(), ABOVE + 1);
    let Some((footer, above)) = window.split_last() else {
        return false;
    };
    trimmed(footer) == CONFIRM_FOOTER
        && above.iter().any(|row| {
            plain(row)
                .trim_start_matches(js_space)
                .starts_with("\u{276f} ")
        })
        && permission_prompt(screen).is_none()
        && dialog(screen).is_none()
        && draft(screen).is_none()
}

#[cfg(test)]
mod tests {
    use super::confirm_shown;
    use crate::dialog::{Dialog, dialog, switch_screens};
    use crate::fixture::nudge::nudge;
    use crate::fixture::{BoxFixture, TRUST, row, screen, screen_of};
    use crate::prompt::permission_prompt;

    fn shown(rows: &[&str]) -> bool {
        confirm_shown(&screen_of(rows))
    }

    #[test]
    fn pos_a_confirm_dialog_with_a_pointer_is_shown() {
        assert!(shown(&TRUST));
        let moved = [
            TRUST[0],
            "",
            "  Yes, I trust this folder",
            "\u{276f} No, exit",
            TRUST[4],
        ];
        assert!(shown(&moved));
        let joined = [
            TRUST[0],
            "",
            "\u{276f}\u{a0}Yes, I trust this folder",
            TRUST[3],
            TRUST[4],
        ];
        assert!(shown(&joined), "a no-break space after the pointer");
        assert!(shown(&[&TRUST[..], &["", "   ", ""]].concat()));
    }

    #[test]
    fn neg_no_pointer_no_footer_or_text_below_is_not_shown() {
        let unpointed = [
            TRUST[0],
            "",
            "  Yes, I trust this folder",
            TRUST[3],
            TRUST[4],
        ];
        assert!(!shown(&unpointed));
        assert!(!shown(&TRUST[..4]));
        assert!(!shown(&[&TRUST[..], &["more text"]].concat()));
        assert!(!shown(&[TRUST[4]]));
        assert!(!shown(&[]));
    }

    #[test]
    fn pos_the_pointer_is_looked_for_in_the_12_rows_above_and_no_further() {
        let with = |between: usize| {
            let mut rows = vec![TRUST[2].to_owned()];
            rows.extend((0..between).map(|i| format!("line {i}")));
            rows.push(TRUST[4].to_owned());
            confirm_shown(&screen_of(&rows))
        };
        assert!(with(11));
        assert!(!with(12));
    }

    #[test]
    fn neg_dialogs_with_their_own_reader_are_not_a_confirm() {
        assert!(!confirm_shown(&screen_of(&nudge())));
        for rows in switch_screens() {
            let shown = screen(120, rows, None);
            assert!(matches!(dialog(&shown), Some(Dialog::Ready(_))));
            assert!(!confirm_shown(&shown));
        }
        let prompt = [
            "Do you want to proceed?",
            "\u{276f} 1. Yes",
            "  2. No",
            "Esc to cancel",
        ];
        assert!(permission_prompt(&screen_of(&prompt)).is_some());
        assert!(!shown(&prompt));
    }

    #[test]
    fn neg_a_quoted_footer_above_the_input_box_is_not_shown() {
        let (boxed, cursor) = BoxFixture::default().rows();
        let mut rows: Vec<_> = TRUST.iter().map(|text| row(text)).collect();
        let at = cursor.1 + u16::try_from(rows.len()).unwrap();
        rows.extend(boxed);
        assert!(!confirm_shown(&screen(120, rows, Some((cursor.0, at)))));
    }
}
