//! `draft.js: surveyBox and the box preparation the survey shares` of `test/survey.test.js`,
//! over Task 4's `survey_box`.

use super::support::{PROMPT, Shot, prompt_screen};
use crate::draft::{BoxMode, DraftText, draft, survey_box};

#[test]
fn pos_survey_box_reads_the_box_the_draft_reader_refuses() {
    let screen = Shot::default().screen();
    assert_eq!(draft(&screen), None);
    let shown = survey_box(&screen).expect("a box");
    assert_eq!(
        (shown.text, shown.mode, shown.ghost),
        (DraftText::Empty, BoxMode::Prompt, true)
    );
    assert_eq!(shown.place.bottom - shown.place.top, 2);
}

#[test]
fn neg_survey_box_keeps_every_other_gate() {
    let unknown = Shot {
        footer: Some("a footer nobody recognises".to_owned()),
        ..Shot::default()
    };
    assert_eq!(survey_box(&unknown.screen()), None);
    let screen = Shot::default().screen();
    let mut outside = screen.clone();
    outside.cursor.row = 0;
    assert_eq!(survey_box(&outside), None);
    let mut cut = screen;
    cut.rows.truncate(3);
    assert_eq!(survey_box(&cut), None);
    assert_eq!(survey_box(&prompt_screen(PROMPT)), None);
}

#[test]
fn pos_a_hidden_cursor_has_no_box_and_no_break_spaces_in_the_footer_read() {
    let screen = Shot::default().screen();
    let mut hidden = screen.clone();
    hidden.cursor.row = u16::MAX;
    assert_eq!(survey_box(&hidden), None);
    let spaced = Shot {
        footer: Some("\u{23f5}\u{23f5}\u{a0}auto\u{a0}mode\u{a0}on".to_owned()),
        ..Shot::default()
    };
    assert!(survey_box(&spaced.screen()).is_some());
}
