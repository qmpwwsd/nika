//! Port map row G15, second half: half marks, bypass and the headers.

use super::fixtures::{Ask, COLS, Mark, SUBMIT, Strip as StripRow, at, opt, row_at};
use super::strip::{ask3, got, headers, review3, strip_of, three};
use crate::fixture::subagents::{Subagents, agent};
use crate::prompt::bypass_window;
use crate::screen::Row;

#[test]
fn neg_a_half_marked_token_and_a_review_without_submit_have_no_strip() {
    let mut half = ask3().rows();
    let row = row_at(&half, "Project  ");
    let mut cells = half[row].cells().to_vec();
    let tools = half[row].text().find("Tools").expect("no Tools");
    // The arrows and boxes are one column each, so the character index is the cell index.
    let at_cell = half[row].text()[..tools].chars().count();
    cells[at_cell].style = Mark::Bg.style();
    half[row] = Row::new(cells);
    assert_eq!(strip_of(half), None);
    let mut no_submit = review3().rows();
    let row = row_at(&no_submit, "Submit");
    no_submit[row] = StripRow {
        tabs: three(),
        current: vec![SUBMIT],
        answered: vec![0, 1, 2],
        submit: false,
        mark: Mark::None,
        bracket: false,
    }
    .row();
    assert_eq!(strip_of(no_submit), None);
}

#[test]
fn pos_bypass_reaches_above_the_last_fifteen_rows_and_under_the_footer() {
    let many = (1..=12)
        .map(|i| opt(&format!("option-{i}"), &["Pick it."]))
        .collect();
    let tall = Ask {
        question: super::fixtures::question_rows(&["Allow bypass permissions?"]),
        options: many,
        ..ask3()
    };
    assert!(!bypass_window(&at(tall.rows(), COLS)));
    assert!(got(tall).bypass);
    let mut tree = ask3().rows();
    let list = Subagents {
        agents: vec![agent("bypass permissions check")],
        ..Subagents::of(0)
    };
    tree.extend(list.rows().iter().map(|t| crate::fixture::row(t)));
    assert!(bypass_window(&at(tree.clone(), COLS)));
    assert!(strip_of(tree).expect("no strip").bypass);
}

#[test]
fn neg_the_strip_owns_its_headers() {
    let mut s = got(ask3());
    s.tabs.pop();
    assert_eq!(headers(&got(ask3())), ["Project", "Tools", "Scope"]);
}
