//! Port map row G2, second half: long labels, padding, agent lists and bypass.

use super::fixtures::{
    Ask, COLS, ask, at, checks, opt, padded, q, question_rows, read, row_at, step, strings,
    texts_rows, trailing, with_agents,
};
use crate::dialog::{Dialog, Reason, dialog};
use crate::fixture::drawn::through_term;
use crate::fixture::spans;
use crate::mode::{Footer, footer};
use crate::prompt::permission_prompt;
use crate::screen::Style;

#[test]
fn neg_a_label_is_wide_when_an_emoji_below_it_would_not_have_fitted_through_a_terminal() {
    // At 70 columns the label row uses 65 cells; the next word needs 4 more and a space.
    let label = "x".repeat(60);
    let shown = Ask {
        cols: 70,
        options: vec![
            opt(&label, &["\u{2705}\u{2705} opens the project."]),
            opt("web-shop", &["y"]),
        ],
        ..ask()
    };
    let read = dialog(&through_term(&at(shown.rows(), 70)));
    assert!(
        matches!(
            read,
            Some(Dialog::Unreadable {
                reason: Reason::Wide,
                ..
            })
        ),
        "{read:?}"
    );
}

#[test]
fn neg_a_label_is_wide_when_a_selector_widens_the_emoji_below_it() {
    // At 70 columns the label row uses 65 cells; each U+1F5A5 U+FE0F takes 2 cells.
    let label = "x".repeat(60);
    let shown = Ask {
        cols: 70,
        options: vec![
            opt(
                &label,
                &["\u{1f5a5}\u{fe0f}\u{1f5a5}\u{fe0f} opens the project."],
            ),
            opt("web-shop", &["y"]),
        ],
        ..ask()
    };
    let read = dialog(&through_term(&at(shown.rows(), 70)));
    assert!(
        matches!(
            read,
            Some(Dialog::Unreadable {
                reason: Reason::Wide,
                ..
            })
        ),
        "{read:?}"
    );
}

#[test]
fn pos_a_long_label_with_a_two_row_description_reads_as_one_option() {
    let label = "web-shop storefront with the long checkout and payments service";
    let long = vec![
        opt("acme-api", &["Open the acme-api project."]),
        opt(
            label,
            &[
                "Open the web-shop project, including the checkout service and the payments gateway, with every shared library it",
                "needs.",
            ],
        ),
        opt("demo-api", &["Open the demo-api project."]),
    ];
    let read = q(Ask {
        tabs: strings(&["Project", "Tools", "Mode"]),
        options: long,
        question: question_rows(&[
            "Which project should I open for the weekly release review today?",
        ]),
        ..ask()
    }
    .rows());
    assert_eq!(read.options[1].label, label);
    let description = read.options[1].description.clone().unwrap();
    assert!(description.starts_with("Open the web-shop project, including "));
    assert!(description.ends_with(" every shared library it needs."));
    assert_eq!(read.tabs.len(), 3);
}

#[test]
fn pos_padding_no_break_spaces_and_trailing_blank_rows_change_nothing() {
    let plain = read(ask().rows());
    assert_eq!(read(padded(ask().rows(), COLS)), plain);
    assert_eq!(read(trailing(ask().rows(), 3)), plain);
    let mut rows = ask().rows();
    let question = row_at(&rows, "Which project");
    rows[question] = spans(&[("Which\u{a0}project should I open?", Style::default())]);
    assert_eq!(read(rows), plain);
}

#[test]
fn pos_a_subagent_list_under_the_footer_is_cut() {
    let plain = read(ask().rows());
    for n in [1, 2, 5] {
        assert_eq!(read(with_agents(ask().rows(), n)), plain, "{n} agents");
    }
    assert!(read(with_agents(ask().rows(), 2)).is_some());
}

#[test]
fn pos_bypass_is_told_from_labels_descriptions_questions_and_rows_above() {
    let bypass = |a: Ask| step(a.rows()).bypass;
    let labels = vec![opt("Bypass permissions", &["x"]), opt("b", &["y"])];
    assert!(bypass(Ask {
        options: labels,
        ..ask()
    }));
    let desc = vec![
        opt("a", &["turn off permission checks (bypass mode)"]),
        opt("b", &["y"]),
    ];
    assert!(bypass(Ask {
        options: desc,
        ..ask()
    }));
    assert!(bypass(Ask {
        question: question_rows(&["Should I BYPASS the checks?"]),
        ..ask()
    }));
    assert!(bypass(Ask {
        above: texts_rows(&["", "the word bypass", ""]),
        ..ask()
    }));
    assert!(!bypass(ask()));
}

#[test]
fn neg_a_question_step_is_not_a_permission_prompt_and_not_a_mode_line() {
    let multi = Ask {
        tabs: strings(&["Tools"]),
        multi: true,
        options: checks(),
        ..ask()
    };
    let screens = [
        ask().rows(),
        Ask {
            focus: 4,
            insert: true,
            ..ask()
        }
        .rows(),
        multi.rows(),
        with_agents(ask().rows(), 2),
    ];
    for rows in screens {
        let shown = at(rows, COLS);
        assert_eq!(permission_prompt(&shown), None);
        assert_eq!(footer(&shown), Footer::Unknown);
    }
}
