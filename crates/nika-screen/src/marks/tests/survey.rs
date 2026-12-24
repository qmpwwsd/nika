//! Map rows M13 (`surveyShown`) and M14 (`followUpShown`).

use crate::fixture::screen_of;
use crate::fixture::subagents::agents;
use crate::marks::{follow_up_shown, survey_shown};
use crate::screen::Screen;

const THANKS: &str = "Thanks for the feedback!";
const ROW: &str = "(Optional) Press [1] to tell us more \u{b7} /feedback";
const OPTIONS: &str = "  1: Bad    2: Fine    3: Good    0: Dismiss";

fn with(lines: &[&str]) -> Vec<String> {
    let mut rows = vec![
        "transcript".to_owned(),
        "\u{2502} > \u{2502}".to_owned(),
        "\u{2570}\u{2500}\u{2500}\u{256f}".to_owned(),
    ];
    rows.extend(lines.iter().map(|line| (*line).to_owned()));
    rows.push("\u{23f5}\u{23f5} auto mode on".to_owned());
    rows
}

fn shown(lines: &[&str]) -> Screen {
    screen_of(&with(lines))
}

fn under_agent(lines: &[&str]) -> Screen {
    screen_of(&[with(lines), agents(1)].concat())
}

fn survey(line: &str) -> bool {
    survey_shown(&shown(&[line]))
}

fn follow_up(line: &str) -> bool {
    follow_up_shown(&shown(&[line]))
}

/// What Task 4 asks of these two: a digit would answer something of the feedback flow.
fn either(screen: &Screen) -> bool {
    survey_shown(screen) || follow_up_shown(screen)
}

/// The row after a rating, for the hostile corpus.
pub(super) fn corpus_screen() -> Screen {
    shown(&[THANKS, ROW])
}

// M13.

#[test]
fn pos_the_question_row_and_the_options_row_are_the_survey() {
    for line in [
        "\u{25cf} How is Claude doing this session? (optional)",
        "  How is Claude doing this session? (optional)",
        OPTIONS,
        "1: Bad 2: Fine 3: Good 0: Dismiss",
    ] {
        assert!(survey(line), "{line}");
    }
    assert!(survey_shown(&under_agent(&[OPTIONS])));
}

#[test]
fn pos_the_other_digit_questions_count_too() {
    for line in [
        "Can Anthropic look at your session transcript to help us improve Claude Code?",
        "\u{25cf} How well is Claude following the instructions you gave earlier in this conversation? (optional)",
        "How was Claude's recollection?",
        "How was Claude\u{2019}s recollection?",
    ] {
        assert!(survey(line), "{line}");
    }
}

#[test]
fn neg_prose_and_other_menus_are_not_the_survey() {
    assert!(!survey_shown(&shown(&[])));
    for line in [
        "I asked: how is Claude doing this session? and it said fine",
        "The survey row reads \"How is Claude doing this session? (optional)\" and then options",
        "  Dismiss",
        "we asked: How is Claude doing this session?",
        "the form says Can Anthropic look at your session transcript?",
        "0: Dismiss",
        "see 1: a list item and later 0: Dismiss",
        "How is Claude doing this session?(optional)",
        "How well is Claude following the instructionsx",
        "1: Bad 10: Dismiss",
        "1: 0: Dismiss",
    ] {
        assert!(!survey(line), "{line}");
    }
}

#[test]
fn neg_an_empty_screen_is_not_the_survey() {
    assert!(!survey_shown(&screen_of::<&str>(&[])));
    assert!(!survey_shown(&screen_of(&[""])));
}

// M14.

#[test]
fn neg_the_row_indented_is_not_the_post_rating_row() {
    for indent in ["  ", "   ", "\t"] {
        assert!(!follow_up(&format!("{indent}{ROW}")), "{indent:?}");
    }
    assert!(!either(&shown(&[&format!("  {ROW}")])));
}

#[test]
fn pos_the_captured_row_and_its_first_half_are_the_post_rating_row() {
    assert!(follow_up_shown(&shown(&[THANKS, ROW])));
    assert!(follow_up(ROW));
    assert!(follow_up_shown(&shown(&[
        "(Optional) Press [1] to tell us more \u{b7}",
        "/feedback"
    ])));
    assert!(follow_up("(Optional) Press [1] to tell us more"));
    assert!(follow_up_shown(&under_agent(&[ROW])));
}

#[test]
fn pos_the_survey_check_stays_survey_only() {
    let question = "\u{25cf} How is Claude doing this session? (optional)";
    assert!(either(&shown(&[THANKS, ROW])));
    assert!(either(&shown(&[question])));
    assert!(either(&shown(&[
        "  1: Bad    2: Fine   3: Good   0: Dismiss"
    ])));
    assert!(!survey_shown(&shown(&[THANKS, ROW])));
    assert!(!follow_up(question));
}

#[test]
fn neg_quoted_rows_other_digits_and_look_alikes_do_not_match() {
    assert!(!follow_up_shown(&shown(&[])));
    let quoted = format!("Claude said: {ROW}");
    for line in [
        THANKS,
        quoted.as_str(),
        "The row reads \"(Optional) Press [1] to tell us more\" and then a link",
        "\u{25cf} (Optional) Press [1] to tell us more",
        "(Optional) Press [2] to tell us more",
        "(Optional) Press [1] to tell us moreover",
        "Press [1] to tell us more",
    ] {
        assert!(!follow_up(line), "{line}");
    }
    assert!(!either(&shown(&[])));
    assert!(!either(&shown(&[THANKS, &quoted])));
}

#[test]
fn neg_an_empty_screen_has_no_post_rating_row() {
    assert!(!follow_up_shown(&screen_of::<&str>(&[])));
    assert!(!follow_up_shown(&screen_of(&[""])));
}
