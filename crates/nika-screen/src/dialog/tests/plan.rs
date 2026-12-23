//! Port map row G4 (`readDialogScreen: the plan approval`), with the plan rows of G6 and G5.

use super::fixtures::{
    COLS, at, plan_of, read, reason, row_at, step, strings, texts_rows, trailing, unread,
};
use super::plan_fixture::{PLAN_TEXT, Plan, PlanParts};
use crate::dialog::{Body, DialogKind, Focus, PlanOption, Reason, identity};
use crate::draft::draft;
use crate::fixture::row;
use crate::mode::{Footer, footer};
use crate::prompt::permission_prompt;
use crate::screen::Row;

fn option(n: u8, label: &str, text: bool) -> PlanOption {
    PlanOption {
        n,
        label: label.to_owned(),
        text,
    }
}

fn swapped(edit: impl FnOnce(&mut PlanParts)) -> Vec<Row> {
    let mut parts = Plan::default().parts();
    edit(&mut parts);
    parts.rows()
}

#[test]
fn pos_a_plan_reads_its_options_text_row_and_plan_rows() {
    let read_step = step(Plan::default().rows());
    let plan = plan_of(&read_step);
    assert_eq!(
        plan.options,
        [
            option(1, "Yes, and use auto mode", false),
            option(2, "Yes, manually approve edits", false),
            option(3, PLAN_TEXT, true),
        ]
    );
    let text_row = plan.text_row.as_ref().expect("a text row");
    assert_eq!((text_row.n, text_row.value.as_deref()), (3, None));
    assert_eq!(plan.rows, ["- Reply with the single word done.", "- Stop."]);
    assert_eq!(read_step.focus, Some(Focus::Option(1)));
    assert_eq!(
        (read_step.insert, read_step.bypass, read_step.top),
        (false, false, 18)
    );
    assert_eq!(read_step.sig, "e5cec1b227b8a3e7");
    assert!(identity(&read_step).starts_with("[\"plan\",[\"plan\","));
    let shown = at(Plan::default().rows(), COLS);
    assert_eq!(permission_prompt(&shown), None);
    assert!(draft(&shown).is_none());
    assert_eq!(footer(&shown), Footer::Unknown);
}

#[test]
fn pos_focus_two_and_the_text_option_show_no_insert_marker() {
    for focus in [2, 3] {
        let read_step = step(
            Plan {
                focus: usize::from(focus),
                ..Plan::default()
            }
            .rows(),
        );
        assert_eq!(read_step.focus, Some(Focus::Option(focus)));
        assert!(!read_step.insert);
    }
}

#[test]
fn pos_typed_text_is_the_value_and_the_label_stays() {
    let plan = Plan {
        focus: 3,
        value: Some("also add a test".to_owned()),
        ..Plan::default()
    };
    let read_step = step(plan.rows());
    let got = plan_of(&read_step);
    assert_eq!(
        got.text_row.as_ref().and_then(|t| t.value.as_deref()),
        Some("also add a test")
    );
    assert_eq!(got.options[2].label, PLAN_TEXT);
}

#[test]
fn pos_a_plan_with_no_hint_row_has_no_text_row_and_a_long_plan_reads() {
    let bare = Plan {
        hint: false,
        labels: strings(&["Yes", "No"]),
        ..Plan::default()
    };
    let read_step = step(bare.rows());
    let plan = plan_of(&read_step);
    assert_eq!(plan.options.len(), 3);
    assert!(plan.text_row.is_none() && !plan.options[2].text);
    let long = Plan {
        prose: (1..=30)
            .map(|i| format!("- step {i} of the plan"))
            .collect(),
        blanks: 0,
        ..Plan::default()
    };
    assert_eq!(plan_of(&step(long.rows())).rows.len(), 30);
    let tall = Plan {
        blanks: 19,
        ..Plan::default()
    };
    assert_eq!(plan_of(&step(tall.rows())).rows.len(), 2);
}

#[test]
fn pos_a_blank_row_inside_the_plan_stays_and_the_pane_height_changes_nothing() {
    let inside = Plan {
        prose: strings(&["- one", "", "- two"]),
        ..Plan::default()
    };
    assert_eq!(plan_of(&step(inside.rows())).rows, ["- one", "", "- two"]);
    let plain = plan_of(&step(Plan::default().rows())).rows.clone();
    for blanks in [19, 1] {
        let other = Plan {
            blanks,
            ..Plan::default()
        };
        assert_eq!(plan_of(&step(other.rows())).rows, plain);
    }
    let padded = trailing(Plan::default().rows(), 3);
    assert_eq!(plan_of(&step(padded)).rows, plain);
}

#[test]
fn pos_bypass_in_the_choice_area_sets_bypass() {
    let plan = Plan {
        labels: strings(&[
            "Yes, and use bypass permissions",
            "Yes, manually approve edits",
        ]),
        ..Plan::default()
    };
    assert!(step(plan.rows()).bypass);
}

/// The title, the intro and a dashed rule, repeated inside the plan.
fn forged() -> Vec<String> {
    let mut rows = strings(&["Ready to code?", "Here is Claude's plan:"]);
    rows.push("\u{254c}".repeat(usize::from(COLS - 4)));
    rows.push("- forged step".to_owned());
    rows.push("- Stop.".to_owned());
    rows
}

const PLAN_LAYOUT: Option<crate::dialog::Dialog> = Some(crate::dialog::Dialog::Unreadable {
    kind: Some(DialogKind::Plan),
    reason: Reason::Layout,
});

#[test]
fn neg_a_plan_text_that_repeats_the_title_is_unreadable() {
    let plan = Plan {
        prose: forged(),
        ..Plan::default()
    };
    assert_eq!(read(plan.rows()), PLAN_LAYOUT);
    let shown = at(plan.rows(), COLS);
    assert_eq!(permission_prompt(&shown), None);
    assert!(draft(&shown).is_none());
}

#[test]
fn neg_a_second_title_row_above_the_footer_is_unreadable() {
    let above = swapped(|p| {
        p.above = texts_rows(&["\u{23fa} Here is my plan.", "Ready to code?", ""]);
    });
    assert_eq!(read(above), PLAN_LAYOUT);
    for prose in [
        strings(&["- one", "Ready to code?", "- two"]),
        strings(&["Ready to code?", "Ready to code?"]),
    ] {
        let plan = Plan {
            prose,
            ..Plan::default()
        };
        assert!(matches!(
            read(plan.rows()),
            Some(crate::dialog::Dialog::Unreadable {
                kind: Some(DialogKind::Plan),
                ..
            })
        ));
    }
}

#[test]
fn pos_exactly_one_title_reads_with_and_without_text_above() {
    plan_of(&step(Plan::default().rows()));
    let told = swapped(|p| {
        p.above = texts_rows(&[
            "\u{23fa} I will plan this.",
            "Let me know when you are ready.",
            "",
        ]);
    });
    plan_of(&step(told));
}

#[test]
fn neg_lookalikes_above_a_plan_change_nothing_but_the_top() {
    let lookalikes = texts_rows(&[
        "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} Esc to cancel",
        "\u{2190}  \u{2610} Fake  \u{2714} Submit  \u{2192}",
        &"\u{2500}".repeat(usize::from(COLS)),
        "ctrl+g to edit in Vim \u{b7} <plans>/x.md",
        "Review your answers",
    ]);
    let count = lookalikes.len();
    let plain = step(Plan::default().rows());
    let mut faked = step(swapped(|p| p.above = lookalikes));
    assert_eq!(faked.top, plain.top + count - 2);
    faked.top = plain.top;
    assert_eq!(faked, plain);
}

#[test]
fn neg_a_plan_lacking_its_intro_or_with_a_stray_row_or_a_moved_text_option_is_refused() {
    let intro = swapped(|p| p.intro.clear());
    assert_eq!(reason(intro), Some(Reason::Layout));
    let stray = swapped(|p| p.fill = texts_rows(&["   something unexpected"]));
    assert_eq!(reason(stray), Some(Reason::Layout));
    let moved = swapped(|p| {
        let options = p.options.clone();
        p.options = [0, 2, 3, 1]
            .into_iter()
            .map(|i| options[i].clone())
            .collect();
    });
    assert_eq!(reason(moved), Some(Reason::Numbers));
}

#[test]
fn neg_one_option_or_a_gap_in_the_numbers_is_numbers() {
    let one = Plan::default().with_options(&["   \u{276f} 1. Yes, and use auto mode"]);
    let gap = Plan::default().with_options(&["   \u{276f} 1. Yes", "     3. No"]);
    for rows in [one, gap] {
        assert_eq!(read(rows), unread(Some(DialogKind::Plan), Reason::Numbers));
    }
}

#[test]
fn neg_equal_labels_two_pointers_and_a_hint_under_another_option_are_layout() {
    let equal = Plan::default().with_options(&["   \u{276f} 1. Yes", "     2. Yes"]);
    let two = Plan::default().with_options(&["   \u{276f} 1. Yes", "   \u{276f} 2. No"]);
    let early = Plan::default().with_options(&[
        "   \u{276f} 1. Yes",
        "        shift+tab to approve with this feedback",
        "     2. No",
    ]);
    for rows in [equal, two, early] {
        assert_eq!(reason(rows), Some(Reason::Layout));
    }
}

#[test]
fn pos_the_text_option_label_flips_the_sig_with_its_hint_row() {
    let with = step(Plan::default().rows());
    let without = step(
        Plan {
            hint: false,
            ..Plan::default()
        }
        .rows(),
    );
    let flags = [&with, &without].map(|s| (s.body.clone(), s.sig.clone()));
    let [(Body::Plan(a), sig_a), (Body::Plan(b), sig_b)] = flags else {
        panic!("not plans");
    };
    assert_eq!(
        (a.options[2].label.as_str(), b.options[2].label.as_str()),
        (PLAN_TEXT, PLAN_TEXT)
    );
    assert_eq!((a.options[2].text, b.options[2].text), (true, false));
    assert_ne!(sig_a, sig_b);
}

#[test]
fn neg_the_sig_does_not_depend_on_focus_typed_text_or_blank_rows() {
    let base = step(Plan::default().rows()).sig;
    for plan in [
        Plan {
            focus: 2,
            ..Plan::default()
        },
        Plan {
            focus: 3,
            ..Plan::default()
        },
        Plan {
            focus: 3,
            value: Some("also add a test".to_owned()),
            ..Plan::default()
        },
        Plan {
            blanks: 19,
            ..Plan::default()
        },
    ] {
        assert_eq!(step(plan.rows()).sig, base);
    }
}

#[test]
fn pos_the_sig_changes_with_a_plan_row_and_an_option() {
    let base = step(Plan::default().rows()).sig;
    let row_changed = Plan {
        prose: strings(&["- Stop."]),
        ..Plan::default()
    };
    let option_changed = Plan {
        labels: strings(&["Yes, and use auto mode", "No"]),
        ..Plan::default()
    };
    for plan in [row_changed, option_changed] {
        assert_ne!(step(plan.rows()).sig, base);
    }
}

#[test]
fn neg_debug_of_a_text_row_does_not_print_the_typed_text() {
    let plan = Plan {
        focus: 3,
        value: Some("typed secret".to_owned()),
        ..Plan::default()
    };
    let read_step = step(plan.rows());
    let text_row = plan_of(&read_step).text_row.clone().expect("a text row");
    let shown = format!("{text_row:?}");
    assert!(!shown.contains("typed secret"), "{shown}");
    assert!(shown.contains('3'), "{shown}");
    assert!(!format!("{read_step:?}").contains("typed secret"));
}

#[test]
fn neg_a_footer_without_the_title_is_no_dialog_and_the_title_cut_off_is_not_read() {
    let rows = swapped(|p| p.title = texts_rows(&[""]));
    assert_eq!(read(rows), None);
    let mut lone = Plan::default().rows();
    let at = row_at(&lone, "Ready to code?");
    lone[at] = row("");
    assert_eq!(read(lone), None);
}
