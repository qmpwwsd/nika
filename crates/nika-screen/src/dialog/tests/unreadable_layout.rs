//! Port map row G8, second half: layout, survey, the order of the reasons and the kind.

use super::fixtures::{
    Ask, COLS, Mark, UPDOWN, ask, at, checks, opt, opts, question_rows, read, reason, reason_at,
    row_at, strings, texts_rows,
};
use super::others::{Plan, exit_rows};
use crate::dialog::{Dialog, DialogKind, Reason, dialog, opt_shape, strip};
use crate::fixture::{row, screen};
use crate::screen::Row;

fn assert_reason(rows: Vec<Row>, want: Reason) {
    assert_eq!(reason(rows), Some(want));
}

fn two_options(second: &str) -> Ask {
    let options = vec![opts()[0].clone(), opt(second, &["Open it."])];
    Ask { options, ..ask() }
}

fn asked(rows: &[&str]) -> Ask {
    Ask {
        question: question_rows(rows),
        ..ask()
    }
}

fn multi_ask() -> Ask {
    Ask {
        multi: true,
        options: checks(),
        ..ask()
    }
}

#[expect(
    clippy::option_option,
    reason = "no dialog, a dialog without a kind, or its kind"
)]
fn kind_of(rows: Vec<Row>) -> Option<Option<DialogKind>> {
    match read(rows)? {
        Dialog::Unreadable { kind, .. } => Some(kind),
        Dialog::Ready(_) => None,
    }
}

#[test]
fn neg_duplicate_or_placeholder_labels_and_glyphs_are_layout() {
    for second in [
        "acme-api",
        "Chat about this",
        "Type something.",
        "web \u{2610} shop",
    ] {
        assert_eq!(
            reason(two_options(second).rows()),
            Some(Reason::Layout),
            "{second}"
        );
    }
    for header in ["A\u{2612}B", "A \u{2612} B"] {
        let tabs = strings(&["Project", header]);
        assert_eq!(
            reason(Ask { tabs, ..ask() }.rows()),
            Some(Reason::Layout),
            "{header}"
        );
    }
}

#[test]
fn neg_a_status_glyph_in_the_question_is_layout() {
    for text in [
        "Pick \u{2610} or \u{2612} ?",
        "Which \u{2714} project?",
        "Which project\u{2612}?",
    ] {
        assert_eq!(
            reason(asked(&[text]).rows()),
            Some(Reason::Layout),
            "{text}"
        );
    }
}

#[test]
fn neg_a_rule_row_or_a_strip_like_row_among_the_question_rows_is_layout() {
    let dashes = "\u{2500}".repeat(30);
    for second in [
        dashes.as_str(),
        "\u{2500}\u{2500} notes \u{2500}\u{2500}",
        " \u{2610} Notes  \u{2610} More",
    ] {
        let rows = asked(&["Which project should I open?", second]).rows();
        assert_eq!(reason(rows), Some(Reason::Layout), "{second}");
    }
    assert_eq!(
        reason(asked(&["Which project should I open?", "It has a dash - in it."]).rows()),
        None
    );
}

#[test]
fn neg_a_footer_and_a_strip_that_disagree_are_layout() {
    assert_reason(
        Ask {
            nav: Some(UPDOWN),
            ..ask()
        }
        .rows(),
        Reason::Layout,
    );
    let one = Ask {
        tabs: strings(&["Project"]),
        nav: Some("Tab/Arrow keys"),
        ..ask()
    };
    assert_reason(one.rows(), Reason::Layout);
    let multi = Ask {
        tabs: strings(&["Tools"]),
        submit: Some(false),
        ..multi_ask()
    };
    assert_reason(multi.rows(), Reason::Layout);
    assert_reason(
        Ask {
            submit: Some(false),
            ..ask()
        }
        .rows(),
        Reason::Layout,
    );
}

#[test]
fn neg_a_header_label_question_or_description_over_its_maximum_is_layout() {
    let header = |n: usize| Ask {
        tabs: vec!["Project".to_owned(), "h".repeat(n)],
        ..ask()
    };
    assert_reason(header(41).rows(), Reason::Layout);
    assert_eq!(
        super::fixtures::q(header(40).rows()).tabs[1].header.len(),
        40
    );
    let label = Ask {
        cols: 400,
        options: vec![opt(&"l".repeat(201), &["d"]), opts()[1].clone()],
        ..ask()
    };
    assert_eq!(reason_at(label.rows(), 400), Some(Reason::Layout));
    let question = |n: usize| Ask {
        cols: 800,
        ..asked(&[&"q".repeat(n)])
    };
    assert_eq!(reason_at(question(501).rows(), 800), Some(Reason::Layout));
    let longest = super::fixtures::q_at(question(500).rows(), 800);
    assert_eq!(longest.question.len(), 500);
    let described = Ask {
        cols: 800,
        options: vec![opt("a", &[&"d".repeat(501)]), opts()[1].clone()],
        ..ask()
    };
    assert_eq!(reason_at(described.rows(), 800), Some(Reason::Layout));
}

#[test]
fn neg_an_unknown_shape_among_the_options_is_layout() {
    let mut mixed = multi_ask().parts().rows();
    let test = row_at(&mixed, "[ ] test");
    mixed[test] = row("  2. test");
    assert_reason(mixed, Reason::Layout);
    for extra in ["  stray row at indent two", ""] {
        let mut parts = ask().parts();
        parts.options.insert(2, row(extra));
        assert_reason(parts.rows(), Reason::Layout);
    }
    let mut pointers = ask().rows();
    let second = row_at(&pointers, "2. web-shop");
    pointers[second] = row("\u{276f} 2. web-shop");
    assert_reason(pointers, Reason::Layout);
    let mut indent = ask().rows();
    let described = row_at(&indent, "Open the acme-api");
    indent[described] = row("      Open the acme-api project.");
    assert_reason(indent, Reason::Layout);
}

#[test]
fn neg_a_button_of_another_tab_is_layout() {
    let early = Ask {
        tabs: strings(&["Tools", "Project"]),
        button: "Submit",
        ..multi_ask()
    };
    assert_reason(early.rows(), Reason::Layout);
    assert_reason(
        Ask {
            current: vec![1],
            button: "Next",
            ..multi_ask()
        }
        .rows(),
        Reason::Layout,
    );
}

#[test]
fn neg_a_feedback_survey_on_screen_wins_over_a_readable_dialog() {
    let above = texts_rows(&[
        "How is Claude doing this session? (optional)",
        "  1: Bad    2: Fine    3: Good    0: Dismiss",
    ]);
    assert_reason(Ask { above, ..ask() }.rows(), Reason::Survey);
}

#[test]
fn neg_the_row_after_a_rating_wins_too_the_thanks_row_and_a_quote_do_not() {
    let thanks = "Thanks for the feedback!";
    let more = "(Optional) Press [1] to tell us more \u{b7} /feedback";
    let above = |rows: &[&str]| {
        Ask {
            above: texts_rows(rows),
            ..ask()
        }
        .rows()
    };
    assert_reason(above(&[thanks, more]), Reason::Survey);
    assert_reason(above(&[more]), Reason::Survey);
    assert_eq!(reason(above(&[thanks])), None);
    assert_eq!(
        reason(above(&[
            "Claude said: (Optional) Press [1] to tell us more"
        ])),
        None
    );
}

#[test]
fn neg_the_first_failing_rule_decides() {
    let wrapped = strings(&[
        "Enter to select \u{b7} Tab/Arrow keys to navigate",
        "\u{b7} Esc to cancel",
    ]);
    let clipped = Ask {
        cols: 70,
        tabs: strings(&["Project", "To\u{2026}"]),
        footer: Some(wrapped.clone()),
        ..ask()
    };
    assert_eq!(reason_at(clipped.rows(), 70), Some(Reason::Clipped));
    let mut cut = clipped.parts();
    cut.footer = ask().parts().footer;
    cut.top = texts_rows(&[""]);
    assert_eq!(reason_at(cut.rows(), 70), Some(Reason::Cut));
    let split = Ask {
        cols: 70,
        footer: Some(wrapped),
        ..ask()
    };
    assert_eq!(reason_at(split.rows(), 70), Some(Reason::Layout));
    let mut split_cut = split.parts();
    split_cut.top = texts_rows(&[""]);
    assert_eq!(reason_at(split_cut.rows(), 70), Some(Reason::Cut));
    let narrow = Ask { cols: 19, ..ask() };
    assert_eq!(reason_at(narrow.rows(), 19), Some(Reason::Wide));
    let mut narrow_cut = narrow.parts();
    narrow_cut.top = texts_rows(&[""]);
    assert_eq!(reason_at(narrow_cut.rows(), 19), Some(Reason::Cut));
    let unmarked = Ask {
        cols: 19,
        mark: Mark::None,
        ..ask()
    };
    assert_eq!(reason_at(unmarked.rows(), 19), Some(Reason::Wide));
    let twice = Ask {
        mark: Mark::None,
        ..two_options("acme-api")
    };
    assert_reason(twice.rows(), Reason::Tab);
}

#[test]
fn neg_the_kind_of_an_unreadable_dialog_is_ask_or_plan_or_none() {
    let unmarked = Ask {
        mark: Mark::None,
        ..ask()
    };
    assert_eq!(kind_of(unmarked.rows()), Some(Some(DialogKind::Ask)));
    let plan = Plan {
        d1: false,
        ..Plan::default()
    };
    assert_eq!(kind_of(plan.rows()), Some(Some(DialogKind::Plan)));
    assert_eq!(kind_of(exit_rows(1)), Some(None));
}

#[test]
fn neg_junk_rows_never_panic_and_a_plain_strip_marks_nothing() {
    for rows in [
        Vec::new(),
        vec![row("")],
        vec![row("Enter to select \u{b7} \u{2191}/\u{2193} to navigate")],
        vec![row(""), row("")],
    ] {
        let shown = screen(COLS, rows, None);
        let _ = (dialog(&shown), strip(&shown), opt_shape(&shown));
    }
    let mut odd = ask().rows();
    let found = row_at(&odd, "Project  ");
    odd[found] = row("\u{2190}  \u{2610} Project  \u{2610} Tools  \u{2714} Submit  \u{2192}");
    assert!(opt_shape(&at(odd.clone(), COLS)));
    assert_reason(odd, Reason::Tab);
}
