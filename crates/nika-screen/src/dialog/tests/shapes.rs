//! Port map rows G5 and G9: the shapes nika recognises and never reads, and
//! what the dialog reader says about other screens.

use super::fixtures::{
    Ask, COLS, ask, at, checks, footer_text, opts, plain_style, read, strings, texts_rows,
    with_agents,
};
use super::others::{exit_rows, nudge_rows};
use super::plan_fixture::Plan;
use super::review_fixture::Review;
use crate::dialog::{Dialog, DialogKind, Reason, dialog};
use crate::fixture::{row, screen, spans};
use crate::mode::{Footer, footer};
use crate::prompt::{bypass_window, permission_prompt};
use crate::screen::Row;

const LAYOUT_NO_KIND: Option<Dialog> = Some(Dialog::Unreadable {
    kind: None,
    reason: Reason::Layout,
});

fn on_screen(rows: Vec<Row>) -> bool {
    dialog(&at(rows, COLS)).is_some()
}

fn rule_row() -> Row {
    row(&"\u{2500}".repeat(usize::from(COLS)))
}

/// An idle input box under some mode line.
fn boxed(text: &str, mode: &str) -> Vec<Row> {
    vec![
        rule_row(),
        row(&format!("\u{276f}\u{a0}{text}")),
        rule_row(),
        row(mode),
    ]
}

fn idle(text: &str) -> Vec<Row> {
    boxed(text, "  \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)")
}

#[test]
fn pos_exit_plan_mode_is_a_dialog_on_screen_and_unreadable() {
    for focus in [1, 2] {
        let rows = exit_rows(focus);
        assert!(on_screen(rows.clone()), "focus {focus}");
        assert_eq!(read(rows.clone()), LAYOUT_NO_KIND);
        assert_eq!(permission_prompt(&at(rows.clone(), COLS)), None);
        assert_eq!(footer(&at(rows, COLS)), Footer::Unknown);
    }
}

#[test]
fn pos_the_auto_mode_nudge_is_a_dialog_on_screen_above_the_input_box() {
    for boxed in [1, 6, 10, 12, 20] {
        let rows = nudge_rows(boxed);
        assert!(on_screen(rows.clone()), "box {boxed}");
        assert_eq!(read(rows.clone()), LAYOUT_NO_KIND, "box {boxed}");
        let shown = at(rows, COLS);
        assert_eq!(footer(&shown), Footer::Unknown, "box {boxed}");
        assert_eq!(permission_prompt(&shown), None);
        assert!(!bypass_window(&shown));
    }
}

#[test]
fn pos_the_nudge_with_a_subagent_list_under_its_mode_line_is_still_the_nudge() {
    assert!(on_screen(with_agents(nudge_rows(1), 2)));
}

#[test]
fn neg_quoted_nudge_rows_above_a_question_dialog_do_not_hide_it() {
    let quoted = texts_rows(&[
        "\u{23fa} The dialog reads:",
        "  Teach auto mode about your environment?",
        "  Enter to confirm \u{b7} Esc to cancel",
        "",
    ]);
    let rows = Ask {
        tabs: strings(&["Mode"]),
        options: vec![
            super::fixtures::opt("bypass permissions", &["Skip every check."]),
            super::fixtures::opt("default", &["Ask each time."]),
        ],
        above: quoted,
        ..ask()
    }
    .rows();
    assert!(on_screen(rows.clone()));
    assert!(bypass_window(&at(rows.clone(), COLS)));
    match read(rows) {
        Some(Dialog::Ready(step)) => assert!(step.bypass),
        other => panic!("not ready: {other:?}"),
    }
}

#[test]
fn neg_quoted_nudge_rows_above_an_idle_input_box_change_nothing() {
    let mut rows = texts_rows(&[
        "\u{23fa} I saw this dialog:",
        "  Teach auto mode about your environment?",
        "  Enter to confirm \u{b7} Esc to cancel",
        "\u{23fa} Anyway, done.",
        "",
    ]);
    rows.extend(idle("hello"));
    let shown = at(rows.clone(), COLS);
    assert!(!on_screen(rows));
    assert_ne!(footer(&shown), Footer::Unknown);
    assert_eq!(permission_prompt(&shown), None);
    assert!(!bypass_window(&shown));
}

#[test]
fn neg_an_idle_box_without_the_nudge_rows_is_no_dialog() {
    assert!(!on_screen(idle("")));
    assert_ne!(footer(&at(idle(""), COLS)), Footer::Unknown);
}

#[test]
fn neg_a_nudge_title_or_footer_alone_is_not_a_dialog() {
    let without = |part: &str| -> Vec<Row> {
        nudge_rows(1)
            .into_iter()
            .filter(|r| !r.text().contains(part))
            .collect()
    };
    assert!(!on_screen(without("Enter to confirm")));
    let no_title = without("Teach auto mode");
    assert!(!on_screen(no_title.clone()));
    assert_ne!(footer(&at(no_title, COLS)), Footer::Unknown);
}

#[test]
fn neg_exit_plan_mode_without_its_title_or_with_another_row_is_not_recognised() {
    let mut no_title = exit_rows(1);
    no_title.retain(|r| !r.text().contains("Exit plan mode?"));
    assert!(!on_screen(no_title));
    assert!(!on_screen(texts_rows(&[
        "\u{23fa} x",
        "",
        "  \u{276f} 1. Yes",
        "    2. No"
    ])));
}

#[test]
fn pos_every_shape_is_on_screen() {
    let wrapped = Ask {
        cols: 70,
        footer: Some(strings(&[
            "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} ctrl+g to",
            "edit in Vim \u{b7} Esc to cancel",
        ])),
        ..ask()
    };
    let multi = Ask {
        tabs: strings(&["Tools"]),
        multi: true,
        options: checks(),
        ..ask()
    };
    for rows in [
        ask().rows(),
        Ask {
            focus: 4,
            insert: true,
            ..ask()
        }
        .rows(),
        multi.rows(),
        Review::default().rows(),
        Plan::default().rows(),
        wrapped.rows(),
    ] {
        assert!(on_screen(rows));
    }
}

#[test]
fn neg_idle_busy_permission_trust_slash_and_empty_screens_are_no_dialog() {
    let busy = boxed("", "  \u{23f8} manual mode on \u{b7} esc to interrupt");
    let permission = texts_rows(&[
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. Yes, and don't ask again",
        "  3. No",
        "",
        "Esc to cancel",
    ]);
    let trust = texts_rows(&[
        "Do you trust the files in this folder?",
        "",
        "\u{276f} 1. Yes, proceed",
        "  2. No, exit",
        "",
        "Enter to confirm \u{b7} Esc to cancel",
    ]);
    let mut slash = idle("/co");
    slash.extend(texts_rows(&[
        "  /compact    Clear history but keep a summary",
        "  /config     Open config panel",
    ]));
    let screens = [
        ("idle", idle("hello")),
        ("busy", busy),
        ("permission", permission),
        ("trust", trust),
        ("slash", slash),
        ("empty", Vec::new()),
        ("blank", vec![row(""), row("")]),
    ];
    for (name, rows) in screens {
        assert!(!on_screen(rows), "{name}");
    }
    assert_eq!(read(idle("hello")), None);
}

#[test]
fn neg_a_lookalike_footer_above_the_real_bottom_row_is_not_a_dialog() {
    let mut rows = vec![row(&footer_text("Tab/Arrow keys", false, false))];
    rows.extend(idle(""));
    assert!(!on_screen(rows));
    let mut quoted = texts_rows(&[
        "ctrl+g to edit in Vim \u{b7} <plans>/x.md",
        "Ready to code?",
    ]);
    quoted.extend(idle(""));
    assert!(!on_screen(quoted));
}

#[test]
fn neg_a_plan_footer_alone_or_a_review_without_cancel_is_not_a_dialog() {
    let plan = texts_rows(&[
        "hello",
        "   ctrl+g to edit in Vim \u{b7} <plans>/demo-api.md",
    ]);
    assert!(!on_screen(plan));
    let mut review = Review::default().rows();
    review.pop();
    assert!(!on_screen(review));
}

#[test]
fn neg_lookalikes_above_a_real_dialog_do_not_change_what_is_read() {
    let fakes = [
        footer_text("Tab/Arrow keys", false, false),
        "\u{2190}  \u{2610} Fake  \u{2714} Submit  \u{2192}".to_owned(),
        "\u{2500}".repeat(usize::from(COLS)),
        "ctrl+g to edit in Vim \u{b7} <plans>/x.md".to_owned(),
        "Ready to code?".to_owned(),
        "Review your answers".to_owned(),
    ];
    let above: Vec<Row> = fakes.iter().map(|t| spans(&[(t, plain_style())])).collect();
    let plain = super::fixtures::step(ask().rows());
    let mut below = super::fixtures::step(Ask { above, ..ask() }.rows());
    // The cut moves down with the rows above (the default has two); nothing else may change.
    assert_eq!(below.top, plain.top + fakes.len() - 2);
    below.top = plain.top;
    assert_eq!(below, plain);
}

#[test]
fn neg_a_permission_prompt_is_a_prompt_not_a_dialog() {
    let permission = texts_rows(&[
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. No",
        "Esc to cancel",
    ]);
    assert!(permission_prompt(&at(permission.clone(), COLS)).is_some());
    assert_eq!(read(permission), None);
}

#[test]
fn pos_a_ready_question_carries_its_top_tabs_and_options() {
    let step = super::fixtures::step(ask().rows());
    let read = super::fixtures::question_of(&step);
    assert_eq!((step.bypass, step.top, read.current), (false, 2, 0));
    assert!(read.other_allowed());
    assert_eq!(read.options.len(), 3);
    let multi = Ask {
        tabs: strings(&["Tools", "Project"]),
        multi: true,
        options: checks(),
        checks: vec![2],
        ..ask()
    };
    let read = super::fixtures::q(multi.rows());
    assert!(read.multi && !read.other_allowed());
    let checked: Vec<bool> = read.options.iter().map(|o| o.checked).collect();
    assert_eq!(checked, [false, true, false]);
}

/// 0.x `final`: one tab and a single-select question.
#[expect(clippy::needless_pass_by_value, reason = "a throwaway screen per call")]
fn is_final(a: Ask) -> bool {
    let read = super::fixtures::q(a.rows());
    read.single() && !read.multi
}

#[test]
fn pos_final_is_one_tab_with_a_single_select_question() {
    assert!(is_final(Ask {
        tabs: strings(&["Project"]),
        ..ask()
    }));
    assert!(!is_final(ask()));
    let multi = Ask {
        tabs: strings(&["Tools"]),
        multi: true,
        options: checks(),
        button: "Submit",
        ..ask()
    };
    assert!(!is_final(multi));
}

#[test]
fn pos_bypass_is_carried_on_the_step() {
    let asked = Ask {
        question: super::fixtures::question_rows(&["Allow bypass?"]),
        options: opts(),
        ..ask()
    };
    assert!(super::fixtures::step(asked.rows()).bypass);
}

#[test]
fn neg_a_screen_without_a_dialog_reads_none_and_an_unreadable_one_says_why() {
    assert_eq!(read(vec![row("hello")]), None);
    assert_eq!(
        read(
            Ask {
                mark: super::fixtures::Mark::None,
                ..ask()
            }
            .rows()
        ),
        Some(Dialog::Unreadable {
            kind: Some(DialogKind::Ask),
            reason: Reason::Tab,
        })
    );
}

#[test]
fn neg_strings_are_cleaned() {
    let options = vec![
        super::fixtures::opt("acme\u{200b}api", &["a\u{202e}b"]),
        super::fixtures::opt("web-shop", &[]),
    ];
    let read = super::fixtures::q(Ask { options, ..ask() }.rows());
    let shown = format!(
        "{} {:?}",
        read.options[0].label, read.options[0].description
    );
    assert!(
        !shown.contains('\u{200b}') && !shown.contains('\u{202e}'),
        "{shown}"
    );
}

#[test]
fn neg_odd_screens_never_panic() {
    for cols in [0, 1, 19, 800] {
        for rows in [
            Vec::new(),
            vec![row("")],
            vec![row("Enter to select \u{b7} \u{2191}/\u{2193} to navigate")],
        ] {
            let shown = screen(cols, rows, None);
            let _ = dialog(&shown);
            let _ = crate::dialog::strip(&shown);
        }
    }
}
