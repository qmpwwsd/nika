//! Port map row G15 (`stripOf`): the strip reads also when the step does not.

use super::fixtures::{
    Ask, BUTTON, COLS, Mark, SUBMIT, Strip as StripRow, ask, at, checks, opt, opts, padded, reason,
    strings, texts_rows, trailing, with_agents,
};
use super::others::{exit_rows, nudge_rows};
use super::plan_fixture::Plan;
use super::review_fixture::Review;
use crate::dialog::{Reason, Strip, dialog, strip};
use crate::prompt::permission_prompt;
use crate::screen::Row;

pub(super) fn three() -> Vec<String> {
    strings(&["Project", "Tools", "Scope"])
}

pub(super) fn ask3() -> Ask {
    Ask {
        tabs: three(),
        ..ask()
    }
}

pub(super) fn strip_of(rows: Vec<Row>) -> Option<Strip> {
    strip(&at(rows, COLS))
}

#[expect(clippy::needless_pass_by_value, reason = "a throwaway screen per call")]
fn of(a: Ask) -> Option<Strip> {
    strip_of(a.rows())
}

pub(super) fn got(a: Ask) -> Strip {
    of(a).expect("no strip")
}

pub(super) fn headers(s: &Strip) -> Vec<&str> {
    s.tabs.iter().map(|t| t.header.as_str()).collect()
}

fn answered(s: &Strip) -> Vec<bool> {
    s.tabs.iter().map(|t| t.answered).collect()
}

pub(super) fn review3() -> Review {
    Review {
        tabs: three(),
        answered: vec![0, 1, 2],
        pairs: three()
            .iter()
            .map(|h| (format!("Question {h}?"), "yes".to_owned()))
            .collect(),
        ..Review::default()
    }
}

fn permission() -> Vec<Row> {
    texts_rows(&[
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. No",
        "Esc to cancel",
    ])
}

#[test]
fn pos_every_tab_of_a_three_tab_form_gives_its_place_and_marks() {
    for at in 0..3 {
        let answered_tabs = if at == 0 { Vec::new() } else { vec![0] };
        let s = got(Ask {
            current: vec![at],
            answered: answered_tabs,
            ..ask3()
        });
        assert_eq!((s.current, s.tabs.len()), (at, 3), "tab {at}");
        assert_eq!(headers(&s), ["Project", "Tools", "Scope"]);
        assert_eq!(answered(&s), [at != 0, false, false]);
        assert_eq!(
            (s.input, s.insert, s.bypass, s.notes, s.editing),
            (false, false, false, false, false)
        );
    }
}

#[test]
fn pos_the_review_step_is_at_the_number_of_questions() {
    let s = strip_of(review3().rows()).expect("no strip");
    assert_eq!((s.current, s.tabs.len()), (3, 3));
    assert_eq!(answered(&s), [true, true, true]);
    let bracket = Review {
        bracket: true,
        ..review3()
    };
    assert_eq!(strip_of(bracket.rows()).map(|s| s.current), Some(3));
}

#[test]
fn pos_input_is_true_on_the_text_row_chat_and_next() {
    assert!(!got(Ask { focus: 1, ..ask3() }).input);
    assert!(!got(Ask { focus: 3, ..ask3() }).input);
    assert!(got(Ask { focus: 4, ..ask3() }).input);
    assert!(
        got(Ask {
            focus: 5,
            ctrl: Some(true),
            ..ask3()
        })
        .input
    );
    let multi = Ask {
        tabs: strings(&["Tools", "Scope"]),
        multi: true,
        options: checks(),
        ..ask()
    };
    assert!(
        !got(Ask {
            focus: 1,
            ..multi.clone()
        })
        .input
    );
    assert!(
        got(Ask {
            focus: BUTTON,
            ..multi
        })
        .input
    );
}

#[test]
fn pos_insert_follows_the_vim_footer_prefix() {
    let s = got(Ask {
        focus: 4,
        insert: true,
        ..ask3()
    });
    assert_eq!((s.insert, s.input), (true, true));
    assert!(!got(Ask { focus: 4, ..ask3() }).insert);
    assert!(!got(Ask { focus: 1, ..ask3() }).insert);
}

#[test]
fn pos_the_answered_marks_come_from_the_strip() {
    let s = got(Ask {
        current: vec![2],
        answered: vec![0, 1],
        ..ask3()
    });
    assert_eq!(answered(&s), [true, true, false]);
    let s = got(Ask {
        current: vec![1],
        answered: vec![2],
        ..ask3()
    });
    assert_eq!(answered(&s), [false, false, true]);
}

#[test]
fn pos_a_step_with_clipped_options_still_gives_the_strip() {
    let mut options = opts();
    options[0] = opt("acme-api\u{2026}", &["Open it."]);
    let clipped = Ask {
        current: vec![1],
        options,
        ..ask3()
    };
    assert_eq!(reason(clipped.rows()), Some(Reason::Clipped));
    assert_eq!(got(clipped).current, 1);
}

#[test]
fn pos_padding_blank_rows_and_an_agent_list_do_not_matter() {
    let rows = Ask {
        current: vec![1],
        ..ask3()
    }
    .rows();
    for shaped in [
        padded(rows.clone(), COLS),
        trailing(rows.clone(), 3),
        with_agents(rows.clone(), 2),
        with_agents(padded(rows.clone(), COLS), 3),
        trailing(padded(rows, COLS), 2),
    ] {
        assert_eq!(strip_of(shaped).map(|s| s.current), Some(1));
    }
}

#[test]
fn pos_bypass_is_a_mention_in_the_question() {
    let question = super::fixtures::question_rows(&["Allow bypass permissions?"]);
    assert!(got(Ask { question, ..ask3() }).bypass);
    assert!(!got(ask3()).bypass);
}

#[test]
fn pos_a_strip_tells_bypass_on_an_unreadable_step() {
    let options = vec![opt("bypass\u{2026}", &["Skip."]), opt("default", &["Ask."])];
    let clipped = Ask { options, ..ask3() };
    assert_eq!(reason(clipped.rows()), Some(Reason::Clipped));
    assert!(got(clipped).bypass);
}

#[test]
fn neg_no_dialog_a_plan_a_prompt_exit_and_the_nudge_have_no_strip() {
    let idle = texts_rows(&["\u{23fa} hello", "\u{276f}\u{a0}"]);
    for rows in [
        idle,
        Plan::default().rows(),
        permission(),
        exit_rows(1),
        nudge_rows(1),
        Vec::new(),
    ] {
        assert_eq!(strip_of(rows), None);
    }
}

#[test]
fn neg_a_one_question_form_has_no_strip() {
    assert_eq!(
        of(Ask {
            tabs: strings(&["Project"]),
            ..ask()
        }),
        None
    );
    let multi = Ask {
        tabs: strings(&["Tools"]),
        multi: true,
        options: checks(),
        button: "Submit",
        ..ask()
    };
    assert_eq!(of(multi), None);
    let review = Review {
        tabs: strings(&["Project"]),
        answered: vec![0],
        pairs: vec![(
            "Which project should I open?".to_owned(),
            "web-shop".to_owned(),
        )],
        ..Review::default()
    };
    assert_eq!(strip_of(review.rows()), None);
}

#[test]
fn neg_two_marks_no_mark_and_a_review_without_the_submit_mark_have_no_strip() {
    assert_eq!(
        of(Ask {
            current: vec![0, 1],
            ..ask3()
        }),
        None
    );
    assert_eq!(
        of(Ask {
            mark: Mark::None,
            ..ask3()
        }),
        None
    );
    assert_eq!(
        of(Ask {
            current: vec![1, SUBMIT],
            ..ask3()
        }),
        None
    );
    assert_eq!(
        strip_of(
            Review {
                current: 0,
                ..review3()
            }
            .rows()
        ),
        None
    );
    assert_eq!(
        strip_of(
            Review {
                mark: Mark::None,
                ..review3()
            }
            .rows()
        ),
        None
    );
    let mut both = review3().rows();
    let row = super::fixtures::row_at(&both, "Submit");
    both[row] = StripRow {
        tabs: three(),
        current: vec![0, SUBMIT],
        answered: vec![0, 1, 2],
        submit: true,
        mark: Mark::Bg,
        bracket: false,
    }
    .row();
    assert_eq!(strip_of(both), None);
}

#[test]
fn neg_an_unknown_or_hand_split_footer_and_a_narrow_pane_have_no_strip() {
    let footer = |rows: &[&str]| Ask {
        footer: Some(strings(rows)),
        ..ask3()
    };
    assert_eq!(of(footer(&["Enter to select"])), None);
    assert_eq!(
        of(footer(&[
            "Enter to select \u{b7} Tab/Arrow keys to",
            "navigate \u{b7} Esc to cancel",
        ])),
        None
    );
    assert_eq!(
        of(Ask {
            nav: Some(super::fixtures::UPDOWN),
            ..ask3()
        }),
        None
    );
    assert_eq!(strip(&at(ask3().rows(), 10)), None);
}

#[test]
fn neg_a_long_or_glyph_header_and_nine_tabs_have_no_strip() {
    let tabs = |second: &str| Ask {
        tabs: strings(&["Project", second]),
        ..ask()
    };
    assert_eq!(of(tabs(&"x".repeat(41))), None);
    assert_eq!(of(tabs("To\u{2610}ls")), None);
    let names = |n: usize| Ask {
        cols: 200,
        tabs: (0..n).map(|i| format!("T{i}")).collect(),
        submit: Some(false),
        ..ask()
    };
    assert_eq!(strip(&at(names(9).rows(), 200)), None);
    assert_eq!(
        strip(&at(names(8).rows(), 200)).map(|s| s.tabs.len()),
        Some(8)
    );
}

#[test]
fn neg_no_strip_when_the_rule_above_it_is_off_screen() {
    let rows = ask3().rows();
    let x = super::fixtures::row_at(&rows, "Project  ");
    assert_eq!(strip_of(rows[x - 1..].to_vec()).map(|s| s.current), Some(0));
    assert_eq!(strip_of(rows[x..].to_vec()), None);
}

#[test]
fn neg_a_plan_or_a_prompt_with_a_strip_like_row_has_no_strip() {
    let mut plan = Plan::default().rows();
    let footer = plan.len() - 1;
    let strip_row = StripRow {
        tabs: three(),
        current: vec![0],
        answered: Vec::new(),
        submit: true,
        mark: Mark::Bg,
        bracket: false,
    }
    .row();
    plan.insert(footer, super::fixtures::rule(COLS));
    plan.insert(footer + 1, strip_row);
    assert!(dialog(&at(plan.clone(), COLS)).is_some());
    assert_eq!(strip_of(plan), None);
    let mut under = ask3().rows();
    under.extend(permission());
    assert!(permission_prompt(&at(under.clone(), COLS)).is_some());
    assert_eq!(strip_of(under), None);
}
