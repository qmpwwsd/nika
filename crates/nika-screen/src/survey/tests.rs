//! The cases of the brief, and the port of `test/survey.test.js`.

mod boxes;
mod ready;
mod refused;
mod support;

pub(crate) use support::PROMPT;
use support::{ASK_FOOTER, O, PLAN_FOOTER, Q, Shot, prompt_screen, ready, text_screen};

use super::{Survey, SurveyStop, survey};
use crate::dialog::dialog;
use crate::marks::survey_shown;
use crate::prompt::permission_prompt;

/// One screen of each survey fixture, for the hostile corpus.
pub(crate) fn corpus_screens() -> Vec<crate::screen::Screen> {
    vec![
        Shot::default().screen(),
        Shot::narrow(42).screen(),
        Shot::default().bash(),
        prompt_screen(PROMPT),
        text_screen(&[Q, O, "", "Ready to code?", "- Stop.", "", PLAN_FOOTER]),
    ]
}

#[test]
fn pos_the_rating_question_is_ready() {
    let shot = Shot::default();
    assert_eq!(
        survey(&shot.screen(), false),
        Some(Survey::Ready {
            sig: "14ee12d0f79196ea".to_owned(),
            top: 2
        })
    );
    assert_eq!(ready(&shot).0, "14ee12d0f79196ea");
}

#[test]
fn neg_a_narrow_pane_that_wraps_the_survey_is_unreadable() {
    for cols in [45, 42, 40] {
        let screen = Shot::narrow(cols).screen();
        assert_eq!(
            survey(&screen, false),
            Some(Survey::Terminal(SurveyStop::Unreadable)),
            "{cols}"
        );
    }
}

#[test]
fn neg_no_survey_while_a_prompt_or_a_dialog_shows() {
    let prompt = prompt_screen(&[&[Q, O], PROMPT].concat());
    assert!(survey_shown(&prompt) && permission_prompt(&prompt).is_some());
    assert_eq!(survey(&prompt, false), None, "a permission prompt");
    let question = text_screen(&[
        Q,
        O,
        "",
        "Which project?",
        " \u{276f} 1. acme-api",
        "   2. web-shop",
        ASK_FOOTER,
    ]);
    assert!(survey_shown(&question) && dialog(&question).is_some());
    assert_eq!(survey(&question, false), None, "a question dialog");
    let plan = text_screen(&[Q, O, "", "Ready to code?", "- Stop.", "", PLAN_FOOTER]);
    assert!(survey_shown(&plan) && dialog(&plan).is_some());
    assert_eq!(survey(&plan, false), None, "a plan approval");
}

#[test]
fn neg_a_draft_in_the_box_stops_the_survey() {
    let shot = Shot::typed(&["x"]);
    assert_eq!(
        survey(&shot.screen(), false),
        Some(Survey::Terminal(SurveyStop::Input))
    );
}
