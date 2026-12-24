//! Tests of the question dialog reader: the describes of `test/dialog.test.js`.

mod bars;
mod capture;
mod fixtures;
mod footers;
mod identity;
mod others;
mod parts;
mod plan;
mod plan_fixture;
mod plan_wrap;
mod preview;
mod preview_layout;
mod preview_view;
mod question;
mod question_more;
mod reading;
mod review;
mod review_answers;
mod review_bar_fixture;
mod review_fixture;
mod review_strict;
mod review_wrap;
mod separators;
mod shapes;
mod strip;
mod strip_marks;
mod switch;
mod switch_fixture;
mod switch_inplace;
mod switch_lower;
mod switch_more;
mod task_list;
mod top;
mod unreadable;
mod unreadable_layout;
mod unreadable_tab;

use crate::screen::{Row, Screen};

/// "Switch model?" over the input box and in its place.
pub(crate) fn switch_screens() -> [Vec<Row>; 2] {
    let question = switch_fixture::Question::default();
    [
        switch_fixture::screen_rows(),
        switch_fixture::in_place(&question, switch_fixture::EIGHTH).rows(),
    ]
}

/// One screen of each dialog fixture, for the hostile corpus.
pub(crate) fn corpus_screens() -> Vec<Screen> {
    let [over, place] = switch_screens();
    // The notes field open, with a note that mentions bypass.
    let noted = others::Preview {
        note: Some("no bypass please".to_owned()),
        editing: true,
        ..others::Preview::default()
    };
    let previews = [
        others::Preview::default(),
        others::pv_80(),
        others::pv_52(),
        noted,
    ];
    let mut screens: Vec<Screen> = previews.iter().map(preview::screen_of).collect();
    screens.extend(
        [
            fixtures::ask().rows(),
            plan_fixture::Plan::default().rows(),
            review_fixture::Review::default().rows(),
            over,
            place,
            others::nudge_rows(1),
            others::exit_rows(1),
        ]
        .map(|rows| fixtures::at(rows, fixtures::COLS)),
    );
    screens
}
