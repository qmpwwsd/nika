//! Port map row G23 (`R8: "Switch model?"`), the readable shapes over the input box.

use super::fixtures::{
    Ask, COLS, at, read, read_at, row_at, step, step_at, switch_of, texts_rows, unread, with_agents,
};
use super::others::{exit_rows, nudge_rows};
use super::plan_fixture::Plan;
use super::switch_fixture::{AUTO, Below, LEAD, Question, TITLE, over_box, screen_rows, sentence};
use crate::dialog::{Focus, PlanOption, Reason, identity};
use crate::draft::draft;
use crate::mode::{Footer, footer};
use crate::prompt::{bypass_window, permission_prompt};
use crate::screen::Row;

fn options(model: &str) -> Vec<PlanOption> {
    [
        (1, format!("Yes, switch to {model}")),
        (2, "No, go back".to_owned()),
    ]
    .into_iter()
    .map(|(n, label)| PlanOption {
        n,
        label,
        text: false,
    })
    .collect()
}

fn shown(question: &Question) -> Vec<Row> {
    over_box(&question.parts(), question.cols, &Below::default())
}

#[test]
fn pos_switch_model_reads_in_both_places() {
    let above = step(screen_rows());
    let q = Question::default();
    let in_place = step(q.parts().rows());
    for read_step in [above, in_place] {
        let got = switch_of(&read_step);
        assert_eq!(got.title, TITLE);
        assert_eq!(got.options, options("model-alpha"));
    }
}

#[test]
fn pos_the_exact_shape_reads_with_its_paragraphs_focus_top_and_sig() {
    let rows = screen_rows();
    let read_step = step(rows.clone());
    let got = switch_of(&read_step);
    assert_eq!(got.paragraphs, [LEAD.to_owned(), sentence("model-alpha")]);
    assert_eq!(read_step.focus, Some(Focus::Option(1)));
    assert_eq!((read_step.insert, read_step.bypass), (false, false));
    assert!(rows[read_step.top].text().chars().all(|c| c == '\u{2500}'));
    assert_eq!(read_step.top, row_at(&rows, TITLE) - 1);
    assert_eq!(read_step.sig, "e170def51cada90c");
    assert!(identity(&read_step).starts_with("[\"plan\",[\"plan\","));
    assert!(identity(&read_step).contains("\"Switch model?\""));
    let screen = at(rows, COLS);
    assert_eq!(footer(&screen), Footer::Unknown);
    assert!(draft(&screen).is_none());
    assert_eq!(permission_prompt(&screen), None);
    assert!(!bypass_window(&screen));
}

#[test]
fn pos_the_focus_moves_without_moving_the_sig_and_another_model_moves_it() {
    let one = step(shown(&Question::default()));
    let two = step(shown(&Question {
        focus: 2,
        ..Question::default()
    }));
    assert_eq!(two.focus, Some(Focus::Option(2)));
    assert_eq!(one.sig, two.sig);
    let beta = step(shown(&Question {
        model: "model-beta",
        ..Question::default()
    }));
    assert_eq!(switch_of(&beta).options, options("model-beta"));
    assert_ne!(beta.sig, one.sig);
}

#[test]
fn pos_a_wrapped_sentence_reads_and_the_sig_is_over_the_text() {
    let mut sigs = Vec::new();
    let mut counts = Vec::new();
    for (cols, wrap) in [(120, 116), (70, 66), (45, 41)] {
        let q = Question {
            cols,
            wrap: Some(wrap),
            ..Question::default()
        };
        counts.push(q.parts().sentence.len());
        let got = step_at(shown(&q), cols);
        assert_eq!(
            switch_of(&got).paragraphs,
            [LEAD.to_owned(), sentence("model-alpha")],
            "{cols}"
        );
        sigs.push(got.sig);
    }
    assert_eq!(counts, [1, 2, 3]);
    assert!(sigs.windows(2).all(|w| w[0] == w[1]));
}

#[test]
fn pos_it_reads_above_a_tall_input_box_and_over_a_subagent_list() {
    for lines in [1, 6, 10, 12] {
        let below = Below {
            lines,
            ..Below::default()
        };
        let q = Question::default();
        let rows = over_box(&q.parts(), q.cols, &below);
        assert_eq!(switch_of(&step(rows.clone())).options.len(), 2, "{lines}");
        assert!(draft(&at(rows, COLS)).is_none(), "{lines}");
    }
    assert_eq!(
        switch_of(&step(with_agents(screen_rows(), 2)))
            .options
            .len(),
        2
    );
}

#[test]
fn neg_a_plan_and_this_question_never_share_a_sig_and_the_others_read_as_before() {
    let plan = step(Plan::default().rows());
    assert_ne!(step(screen_rows()).sig, plan.sig);
    assert!(matches!(plan.body, crate::dialog::Body::Plan(_)));
    assert_eq!(read(nudge_rows(1)), unread(None, Reason::Layout));
    assert!(matches!(
        step(Ask::default().rows()).body,
        crate::dialog::Body::Question(_)
    ));
}

#[test]
fn neg_the_nudge_and_the_exit_dialog_are_never_ready() {
    for rows in [nudge_rows(1), exit_rows(1)] {
        assert_eq!(read(rows), unread(None, Reason::Layout));
    }
}

#[test]
fn neg_a_mixed_rule_over_the_title_is_not_switch_model() {
    let q = Question::default();
    let mixed = format!("{}{}", "\u{2594}".repeat(10), "\u{2500}".repeat(110));
    let mut parts = q.parts();
    parts.top = texts_rows(&[&mixed]);
    let rows = over_box(&parts, q.cols, &Below::default());
    assert_eq!(read(rows), unread(None, Reason::Layout));
    let rows = parts.rows();
    assert_eq!(read(rows), unread(None, Reason::Layout));
}

#[test]
fn neg_switch_model_without_a_rule_is_unreadable() {
    let q = Question::default();
    let mut parts = q.parts();
    parts.top.clear();
    parts.above.clear();
    let mut rows = texts_rows(&["\u{23fa} The dialog reads:", ""]);
    rows.extend(over_box(&parts, q.cols, &Below::default()));
    let screen = at(rows, COLS);
    assert_eq!(crate::dialog::dialog(&screen), unread(None, Reason::Layout));
    assert_eq!(footer(&screen), Footer::Unknown);
    assert!(draft(&screen).is_none());
}

#[test]
fn neg_no_plain_rule_over_the_title_is_layout_never_missed() {
    let q = Question::default();
    let dashed = "\u{254c}".repeat(120);
    let labelled = format!("\u{2500}\u{2500} name {}", "\u{2500}".repeat(112));
    let cases = [
        ("none", Vec::new()),
        ("dashed", texts_rows(&[&dashed])),
        ("text", texts_rows(&["  Claude says hello"])),
        ("labelled", texts_rows(&[&labelled])),
    ];
    for (name, top) in cases {
        let mut parts = q.parts();
        parts.top = top;
        let rows = over_box(&parts, q.cols, &Below::default());
        assert_eq!(read(rows), unread(None, Reason::Layout), "{name}");
    }
}

#[test]
fn neg_a_missing_title_or_footer_or_another_footer_is_no_dialog() {
    let q = Question::default();
    let mut no_title = q.parts();
    no_title.title.clear();
    let mut no_foot = q.parts();
    no_foot.footer.clear();
    let mut cases = vec![no_title, no_foot];
    for other in [
        "Enter to confirm \u{b7} Esc to go back",
        "Enter to select \u{b7} Esc to cancel",
        "Enter to confirm",
        "Esc to cancel",
    ] {
        let mut parts = q.parts();
        parts.footer = texts_rows(&[&format!("  {other}")]);
        cases.push(parts);
    }
    for parts in cases {
        let rows = over_box(&parts, q.cols, &Below::default());
        assert_eq!(read(rows), None);
    }
}

#[test]
fn neg_the_title_quoted_above_an_idle_box_is_no_dialog() {
    let mut rows = texts_rows(&[
        "\u{23fa} I saw this dialog:",
        &format!("  {TITLE}"),
        "\u{23fa} Anyway, done.",
        "",
    ]);
    rows.extend(
        crate::fixture::nudge::nudge()
            .iter()
            .skip(12)
            .map(|t| crate::fixture::row(t)),
    );
    let screen = at(rows, COLS);
    assert_eq!(crate::dialog::dialog(&screen), None);
}

#[test]
fn neg_up_to_three_status_rows_are_seen_and_four_are_not() {
    for (n, seen) in [
        (0, true),
        (1, true),
        (2, true),
        (3, true),
        (4, false),
        (5, false),
    ] {
        let below = Below {
            status: (0..n).map(|i| format!("status {i}")).collect(),
            mode: AUTO,
            ..Below::default()
        };
        let q = Question::default();
        let rows = over_box(&q.parts(), q.cols, &below);
        assert_eq!(read(rows).is_some(), seen, "{n} status rows");
    }
}

#[test]
fn neg_the_title_must_sit_within_24_non_blank_rows_of_the_footer() {
    let lead = |n: usize| {
        let q = Question::default();
        let mut parts = q.parts();
        parts.lead = texts_rows(&vec!["  filler row"; n]);
        over_box(&parts, q.cols, &Below::default())
    };
    assert_eq!(switch_of(&step(lead(20))).title, TITLE);
    assert_eq!(read(lead(21)), None);
    let narrow = Question {
        cols: 24,
        model: "model-alpha-with-a-long-name",
        ..Question::default()
    };
    assert_eq!(switch_of(&step(shown(&narrow))).title, TITLE);
    assert_eq!(read_at(shown(&narrow), 24).map(|_| ()), Some(()));
}
