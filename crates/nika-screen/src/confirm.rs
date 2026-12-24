//! Dialogs that Claude shows before its first hook: trust this folder, external imports.
//!
//! The trust dialog is captured (Claude 2.1.357, live check LC-1); the dialog for external
//! imports was seen on 2.1.358, its blank rows not recorded. No title is matched (decision
//! D-36): the answer says only "needs you", and it never answers.

use crate::dialog::dialog;
use crate::draft::draft;
use crate::footer::{CONFIRM_FOOTERS, numbered_tail};
use crate::prompt::permission_prompt;
use crate::screen::Screen;
use crate::text::{js_space, plain, trimmed};

/// The non-blank rows above the footer that are searched for the pointer.
const ABOVE: usize = 12;
/// The footer of the dialog for external imports. The other readers of `CONFIRM_FOOTERS` do not
/// take it.
const IMPORTS_FOOTER: &str = "enter to confirm \u{b7} esc to disable";

fn is_footer(row: &str) -> bool {
    CONFIRM_FOOTERS.contains(&row) || row == IMPORTS_FOOTER
}

/// The rows above the footer, which is the last row, or the last two when wrapped once.
fn above_footer<'a, 't>(rows: &'a [(usize, &'t str)]) -> Option<&'a [(usize, &'t str)]> {
    let (&(last_at, last), above) = rows.split_last()?;
    if is_footer(&trimmed(last)) {
        return Some(above);
    }
    let (&(at, first), above) = above.split_last()?;
    let joined = format!("{} {}", trimmed(first), trimmed(last));
    (at + 1 == last_at && is_footer(&joined)).then_some(above)
}

/// Whether a dialog without a reader of its own waits for the user: the screen ends in Claude's
/// confirm footer, one of the 12 non-blank rows above it starts with the pointer, and no other
/// reader knows the screen.
#[must_use]
pub fn confirm_shown(screen: &Screen) -> bool {
    let texts = screen.texts();
    let window = numbered_tail(&texts, ABOVE + 2);
    let Some(above) = above_footer(&window) else {
        return false;
    };
    above[above.len().saturating_sub(ABOVE)..]
        .iter()
        .any(|(_, row)| {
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
    use crate::fixture::{BoxFixture, IMPORTS, TRUST, TRUST_NARROW, row, screen, screen_of};
    use crate::footer::{model_dialog_at, nudge_footer_at};
    use crate::prompt::permission_prompt;

    const CAPITALS: &str = "Enter to confirm \u{b7} Esc to cancel";

    fn shown(rows: &[&str]) -> bool {
        confirm_shown(&screen_of(rows))
    }

    /// The captured dialog with the rows from `at` replaced by `new`.
    fn changed<'a>(at: usize, new: &[&'a str]) -> Vec<&'a str> {
        let mut rows = TRUST.to_vec();
        rows.splice(at..at + new.len(), new.iter().copied());
        rows
    }

    fn narrow(rows: &[&str]) -> bool {
        confirm_shown(&screen(30, rows.iter().map(|r| row(r)).collect(), None))
    }

    #[test]
    fn pos_a_confirm_dialog_with_a_pointer_is_shown() {
        let captured = TRUST.iter().map(|r| row(r)).collect();
        assert!(confirm_shown(&screen(100, captured, None)));
        let moved = changed(7, &["   No, exit", " \u{276f} Yes, I trust this folder"]);
        assert!(shown(&moved));
        let joined = changed(7, &[" \u{276f}\u{a0}No, exit"]);
        assert!(shown(&joined), "a no-break space after the pointer");
        assert!(shown(&[&TRUST[..], &["", "   ", ""]].concat()));
    }

    #[test]
    fn pos_the_footer_in_capitals_is_shown() {
        assert!(shown(&changed(10, &[CAPITALS])));
        let wrapped = [TRUST[7], " Enter to confirm \u{b7} Esc to", " cancel"];
        assert!(narrow(&wrapped));
    }

    #[test]
    fn neg_a_footer_of_mixed_spelling_or_with_more_text_is_not_shown() {
        for footer in [
            "Enter to confirm \u{b7} esc to cancel",
            "enter to confirm \u{b7} Esc to cancel",
            "enter to confirm \u{b7} esc to cancel now",
            "press enter to confirm \u{b7} esc to cancel",
        ] {
            assert!(!shown(&changed(10, &[footer])), "{footer}");
        }
    }

    #[test]
    fn pos_a_footer_wrapped_once_is_shown() {
        assert!(narrow(&TRUST_NARROW));
    }

    #[test]
    fn neg_half_a_footer_a_split_footer_or_three_rows_are_not_shown() {
        let head = &TRUST_NARROW[..12];
        let (first, second) = (TRUST_NARROW[12], TRUST_NARROW[13]);
        assert!(!narrow(&[head, &[second]].concat()), "only the second half");
        assert!(
            !narrow(&[head, &[first, "", second]].concat()),
            "a blank row"
        );
        let three = [" enter to confirm \u{b7}", " esc to", second];
        assert!(!narrow(&[head, &three].concat()), "three rows");
        assert!(!narrow(&[head, &[first, second, "more text"]].concat()));
    }

    #[test]
    fn neg_no_pointer_no_footer_or_text_below_is_not_shown() {
        let unpointed = changed(7, &["   No, exit"]);
        assert!(!shown(&unpointed));
        assert!(!shown(&TRUST[..10]));
        assert!(!shown(&[&TRUST[..], &["more text"]].concat()));
        assert!(!shown(&[TRUST[10]]));
        assert!(!shown(&[]));
    }

    #[test]
    fn pos_the_pointer_is_looked_for_in_the_12_rows_above_and_no_further() {
        let with = |between: usize, footer: &[&str]| {
            let mut rows = vec![TRUST[7].to_owned()];
            rows.extend((0..between).map(|i| format!("line {i}")));
            rows.extend(footer.iter().map(|&r| r.to_owned()));
            confirm_shown(&screen_of(&rows))
        };
        for footer in [&TRUST[10..], &TRUST_NARROW[12..]] {
            assert!(with(11, footer));
            assert!(!with(12, footer));
        }
    }

    /// The imports dialog with `footer` as its last row.
    fn imports_with(footer: &str) -> Vec<&str> {
        let mut rows = IMPORTS.to_vec();
        rows[IMPORTS.len() - 1] = footer;
        rows
    }

    #[test]
    fn pos_the_imports_dialog_is_shown() {
        assert!(shown(&IMPORTS));
    }

    #[test]
    fn pos_the_imports_dialog_with_blank_rows_between_its_groups_is_shown() {
        let mut rows = IMPORTS.to_vec();
        for at in [11, 9, 7, 4, 2] {
            rows.insert(at, "");
        }
        assert!(shown(&rows));
    }

    #[test]
    fn pos_the_imports_footer_wrapped_once_in_a_narrow_pane_is_shown() {
        assert!(narrow(&[
            "──────────────────────────────",
            "  Allow external CLAUDE.md",
            "  file imports?",
            "  \u{276f} No, disable external",
            "    imports",
            "    Yes, allow external",
            "    imports",
            "  enter to confirm \u{b7} esc to",
            "  disable",
        ]));
    }

    #[test]
    fn neg_an_imports_footer_of_another_spelling_or_with_more_text_is_not_shown() {
        for footer in [
            "Enter to confirm \u{b7} Esc to disable",
            "Enter to confirm \u{b7} esc to disable",
            "enter to confirm \u{b7} Esc to disable",
            "enter to confirm \u{b7} esc to disable now",
            "press enter to confirm \u{b7} esc to disable",
        ] {
            assert!(!shown(&imports_with(footer)), "{footer}");
        }
    }

    #[test]
    fn neg_the_imports_dialog_without_a_pointer_or_with_text_below_is_not_shown() {
        let mut unpointed = IMPORTS.to_vec();
        unpointed[9] = "    No, disable external imports";
        assert!(!shown(&unpointed));
        assert!(!shown(&[&IMPORTS[..], &["more text"]].concat()));
    }

    #[test]
    fn neg_the_nudge_and_switch_model_do_not_take_the_imports_footer() {
        let swapped = |texts: &[String]| -> Vec<String> {
            let footer = |row: &String| {
                if row.trim() == CAPITALS {
                    IMPORTS[IMPORTS.len() - 1].to_owned()
                } else {
                    row.clone()
                }
            };
            texts.iter().map(footer).collect()
        };
        let texts = screen_of(&nudge()).texts();
        assert!(nudge_footer_at(&texts).is_some());
        assert!(nudge_footer_at(&swapped(&texts)).is_none());
        let mut found = 0;
        for rows in switch_screens() {
            let texts = screen(120, rows, None).texts();
            let ready =
                |texts: &[String]| matches!(dialog(&screen_of(texts)), Some(Dialog::Ready(_)));
            assert!(ready(&texts));
            assert!(!ready(&swapped(&texts)));
            if model_dialog_at(&texts).is_some() {
                found += 1;
                assert!(model_dialog_at(&swapped(&texts)).is_none());
            }
        }
        assert!(found > 0);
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
