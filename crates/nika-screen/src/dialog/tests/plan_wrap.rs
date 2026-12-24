//! The plan and review rows of port map G8 (wrapped prompts and footers, F3, F3b, F3c), G9 and
//! G10 (`top`).

use super::fixtures::{
    COLS, at, dim, plan_of, read_at, reason, reason_at, row_at, step, texts_rows, trailing, unread,
    with_agents,
};
use super::plan_fixture::{Plan, PlanParts};
use super::review_fixture::{Review, WARN_OLD, pairs_of};
use crate::dialog::{DialogKind, Reason, dialog};
use crate::fixture::spans;
use crate::screen::Row;

const P1: &str = "   Claude has written up a plan and is ready to execute. Would you like to";
const NARROW: u16 = 85;

fn wrap2() -> Vec<&'static str> {
    vec![P1, "   proceed?"]
}

fn wrap3() -> Vec<&'static str> {
    vec![
        "   Claude has written up a plan and is ready",
        "   to execute. Would you like",
        "   to proceed?",
    ]
}

fn wrapped(prompt: &[&str]) -> PlanParts {
    let mut parts = Plan {
        cols: NARROW,
        ..Plan::default()
    }
    .parts();
    parts.prompt = prompt.iter().map(|t| spans(&[(t, dim())])).collect();
    parts
}

/// The plan's opening dashed rule and its intro are above the first row on screen.
fn top_off(mut parts: PlanParts) -> PlanParts {
    parts.intro.clear();
    parts.d1.clear();
    parts
}

fn plan_unread(reason: Reason) -> Option<crate::dialog::Dialog> {
    unread(Some(DialogKind::Plan), reason)
}

fn narrow(parts: &PlanParts) -> Option<crate::dialog::Dialog> {
    read_at(parts.rows(), NARROW)
}

#[test]
fn neg_a_clipped_plan_option_label_is_clipped() {
    let clipped = Plan {
        labels: super::fixtures::strings(&[
            "Yes, and use auto mo\u{2026}",
            "Yes, manually approve edits",
        ]),
        ..Plan::default()
    };
    assert_eq!(reason(clipped.rows()), Some(Reason::Clipped));
    assert_eq!(reason(Plan::default().rows()), None);
}

#[test]
fn neg_a_plan_lacking_a_dashed_rule_is_cut_and_a_lacking_prompt_is_layout() {
    let swap = |edit: fn(&mut PlanParts)| {
        let mut parts = Plan::default().parts();
        edit(&mut parts);
        parts.rows()
    };
    assert_eq!(reason(swap(|p| p.d1.clear())), Some(Reason::Cut));
    assert_eq!(reason(swap(|p| p.d2.clear())), Some(Reason::Cut));
    assert_eq!(reason(swap(|p| p.prompt.clear())), Some(Reason::Layout));
    let cut = swap(|p| {
        p.prompt = texts_rows(&[
            "   Claude has written up a plan and is ready to execute. Would you like to p\u{2026}",
        ]);
    });
    assert_eq!(reason(cut), Some(Reason::Layout));
}

#[test]
fn pos_a_plan_whose_prompt_wraps_is_wide_with_both_rules_and_with_the_top_off() {
    for prompt in [wrap2(), wrap3()] {
        for parts in [wrapped(&prompt), top_off(wrapped(&prompt))] {
            assert_eq!(narrow(&parts), plan_unread(Reason::Wide), "{prompt:?}");
        }
    }
    assert!(dialog(&at(wrapped(&wrap2()).rows(), NARROW)).is_some());
}

#[test]
fn neg_a_wrapped_prompt_that_does_not_join_is_not_proven() {
    let cases: [(&str, Vec<&str>); 9] = [
        ("a word changed", vec![P1, "   continue?"]),
        ("a row missing", vec![P1]),
        ("a blank row before", vec!["", P1, "   proceed?"]),
        ("a blank row between", vec![P1, "", "   proceed?"]),
        (
            "indent 2",
            vec![
                "  Claude has written up a plan and is ready to execute. Would you like to",
                "  proceed?",
            ],
        ),
        (
            "indent 4",
            vec![
                "    Claude has written up a plan and is ready to execute. Would you like to",
                "    proceed?",
            ],
        ),
        ("second row indent 5", vec![P1, "     proceed?"]),
        (
            "four rows",
            vec![
                "   Claude has written up a plan",
                "   and is ready to execute.",
                "   Would you like",
                "   to proceed?",
            ],
        ),
        ("start twice", vec![P1, "   proceed? proceed?"]),
    ];
    for (name, prompt) in cases {
        assert_eq!(
            reason_at(top_off(wrapped(&prompt)).rows(), NARROW),
            Some(Reason::Cut),
            "{name}, top off"
        );
        assert_eq!(
            reason_at(wrapped(&prompt).rows(), NARROW),
            Some(Reason::Layout),
            "{name}, both rules"
        );
    }
}

#[test]
fn pos_a_plan_that_fits_reads_and_its_top_off_screen_is_cut() {
    plan_of(&step(Plan::default().rows()));
    assert_eq!(
        reason(top_off(Plan::default().parts()).rows()),
        Some(Reason::Cut)
    );
}

fn footer2() -> Vec<Row> {
    let path = format!("<plans>/{}.md", "demo-api-plan-".repeat(8));
    let second: String = format!("   {path}")
        .chars()
        .take(usize::from(NARROW))
        .collect();
    vec![
        spans(&[("   ctrl+g to edit in Vim \u{b7}", dim())]),
        spans(&[(&second, dim())]),
    ]
}

#[test]
fn pos_a_wrapped_plan_footer_is_wide_not_cut() {
    let mut base = Plan {
        cols: NARROW,
        ..Plan::default()
    }
    .parts();
    base.footer = footer2();
    assert_eq!(narrow(&base), plan_unread(Reason::Wide));
    assert_eq!(narrow(&top_off(base)), plan_unread(Reason::Wide));
}

#[test]
fn neg_a_one_row_footer_with_the_top_off_is_still_cut() {
    let at = |cols: u16| {
        let mut parts = top_off(
            Plan {
                cols,
                ..Plan::default()
            }
            .parts(),
        );
        parts.footer = vec![spans(&[(
            "   ctrl+g to edit in Vim \u{b7} <plans>/demo-api.md",
            dim(),
        )])];
        reason_at(parts.rows(), cols)
    };
    assert_eq!(at(NARROW), Some(Reason::Cut));
    assert_eq!(at(106), Some(Reason::Cut));
}

#[test]
fn neg_a_wrapped_option_label_or_footer_is_wide() {
    let labels = Plan::default().with_options(&[
        "   \u{276f} 1. Yes, and use auto mode and a very long",
        "     continuation of that label",
        "     2. Yes, manually approve edits",
    ]);
    assert_eq!(reason(labels), Some(Reason::Wide));
    let mut parts = Plan {
        cols: 60,
        ..Plan::default()
    }
    .parts();
    parts.footer = texts_rows(&["   ctrl+g to edit in Vim \u{b7}", "   <plans>/demo-api.md"]);
    assert_eq!(reason_at(parts.rows(), 60), Some(Reason::Wide));
}

#[test]
fn neg_a_pane_too_narrow_is_wide_never_cut() {
    let parts = top_off(Plan::default().parts());
    assert_eq!(read_at(parts.rows(), 19), plan_unread(Reason::Wide));
}

#[test]
fn neg_a_survey_on_screen_wins_over_a_readable_plan() {
    let mut parts = Plan::default().parts();
    parts.above = texts_rows(&[
        "How is Claude doing this session? (optional)",
        "  1: Bad    2: Fine    3: Good    0: Dismiss",
    ]);
    assert_eq!(reason(parts.rows()), Some(Reason::Survey));
}

#[test]
fn pos_the_review_top_is_the_rule_above_the_strip() {
    let shapes = [
        Review::default(),
        Review {
            warn: Some(WARN_OLD.to_owned()),
            answered: vec![0],
            pairs: pairs_of(&[("Which project should I open?", "web-shop")]),
            ..Review::default()
        },
        Review {
            bracket: true,
            ..Review::default()
        },
    ];
    for review in shapes {
        for rows in [
            review.rows(),
            trailing(review.rows(), 2),
            with_agents(review.rows(), 1),
        ] {
            let top = step(rows.clone()).top;
            assert_eq!(top, row_at(&rows, "Project") - 1);
            assert!(rows[top].text().trim().chars().all(|c| c == '\u{2500}'));
        }
    }
}

#[test]
fn pos_the_plan_top_is_the_rule_under_the_closing_dashed_rule() {
    let plans = [
        Plan::default(),
        Plan {
            blanks: 0,
            ..Plan::default()
        },
        Plan {
            blanks: 20,
            ..Plan::default()
        },
        Plan {
            prose: super::fixtures::strings(&["- one", "- two", "", "- three"]),
            ..Plan::default()
        },
        Plan {
            focus: 3,
            value: Some("typed words".to_owned()),
            ..Plan::default()
        },
    ];
    for plan in plans {
        for rows in [
            plan.rows(),
            trailing(plan.rows(), 4),
            with_agents(plan.rows(), 1),
        ] {
            let top = step(rows.clone()).top;
            assert_eq!(top, row_at(&rows, "Claude has written up a plan") - 1);
            assert!(rows[top].text().trim().chars().all(|c| c == '\u{2500}'));
            assert!(row_at(&rows, "Ready to code?") < top);
            assert!(row_at(&rows, "Here is Claude") < top);
            assert!(top >= 1 && top < rows.len());
        }
    }
    assert_eq!(COLS, 120);
}
