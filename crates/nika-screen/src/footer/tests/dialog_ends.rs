//! M16 and M17: the last rows of Claude's dialogs, the wrapped question footer among them.

use super::builders::{Subagents, agent, agents};
use super::{AUTO, BOX, PLAN, end_row, join, last_row, lines, mode, window};
use crate::footer::{ask_footer_rows, footer_end, is_dialog_end, is_rule_row, prompt_parts};
use crate::mode::{Footer, Mode, footer_of};
use crate::text::mentions_bypass;

const ONE: &str = "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel";
const MANY: &str = "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} Esc to cancel";
const INSERT: &str = "-- INSERT -- \u{b7} Enter to select \u{b7} Tab/Arrow keys to navigate \
                      \u{b7} ctrl+g to edit in Vim";
const NORMAL: &str = "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} ctrl+g to edit \
                      in Nvim \u{b7} Esc to cancel";
const BARE: &str = "Enter to select \u{b7} \u{2191}/\u{2193} to navigate";
const PLAN_END: &str = "ctrl+g to edit in Vim \u{b7} <plans>/demo-api.md";

fn body(end: &str) -> Vec<String> {
    lines(&[
        "transcript line",
        "",
        "Which project should I open?",
        "",
        "\u{276f} 1. acme-api",
        "  2. Type something.",
        end,
    ])
}

#[test]
fn pos_a_rule_row_is_two_or_more_dashes_plain_or_labelled() {
    let two = "\u{2500}\u{2500}";
    for row in [two.to_owned(), format!("{two} demo-session \u{2500}")] {
        assert!(is_rule_row(&row), "{row}");
    }
}

#[test]
fn neg_a_short_indented_or_dashed_label_row_is_no_rule() {
    let two = "\u{2500}\u{2500}";
    for row in [
        "\u{2500}".to_owned(),
        format!("  {two}"),
        format!("{two} a\u{2500}b \u{2500}"),
        format!("{two} label"),
    ] {
        assert!(!is_rule_row(&row), "{row}");
    }
}

// M16.

#[test]
fn pos_every_footer_variant_the_review_end_and_the_plan_footer_end_a_dialog() {
    let padded = format!("  {MANY}  ");
    let nbsp = MANY.replace(' ', "\u{a0}");
    let plan = format!("   {PLAN_END}");
    for row in [
        ONE,
        MANY,
        INSERT,
        NORMAL,
        BARE,
        PLAN_END,
        "2. Cancel",
        "  2. Cancel",
        "\u{276f} 2. Cancel",
        &padded,
        &nbsp,
        &plan,
    ] {
        assert!(is_dialog_end(row), "{row:?}");
    }
}

#[test]
fn neg_other_footers_mode_lines_and_options_end_no_dialog() {
    let auto = AUTO;
    for row in [
        "Esc to cancel",
        "Enter to confirm \u{b7} Esc to cancel",
        auto,
        "1. Submit answers",
        "  2. Cancel please",
        "3. Cancel",
        "Enter to select",
        "Enter to select \u{b7} j/k to navigate",
        "xx Enter to select \u{b7} \u{2191}/\u{2193} to navigate",
        "ctrl+g to edit in Vim",
        "ctrl+g to edit in Vim \u{b7}",
        "ctrl+g to edit in  \u{b7}",
        "",
        "   ",
    ] {
        assert!(!is_dialog_end(row), "{row:?}");
    }
}

#[test]
fn pos_the_subagent_list_under_each_dialog_end_is_cut() {
    for end in [ONE, MANY, INSERT, NORMAL, BARE, PLAN_END, "  2. Cancel"] {
        for n in [1, 2] {
            let rows = join(&body(end), &agents(n));
            assert_eq!(last_row(&rows), end, "{end} / {n}");
            assert_eq!(footer_of(&rows), Footer::Unknown, "{end} / {n}");
        }
    }
    assert_eq!(end_row(&join(&body(MANY), &agents(1))), MANY);
}

#[test]
fn neg_a_label_that_mentions_bypass_is_outside_the_cut_window() {
    let tree = Subagents {
        agents: vec![agent("check the bypass settings")],
        ..Subagents::of(0)
    };
    let rows = join(&body(MANY), &tree.rows());
    assert_eq!(last_row(&rows), MANY);
    assert!(!mentions_bypass(&window(&rows).join(" ")));
}

#[test]
fn neg_the_tree_under_an_unknown_row_stays() {
    for end in [
        "Esc to cancel",
        "Enter to confirm \u{b7} Esc to cancel",
        "  2. No",
        "Do you want to proceed?",
        "1. Submit answers",
    ] {
        let rows = join(&body(end), &agents(2));
        assert_ne!(last_row(&rows), end, "{end}");
        assert!(last_row(&rows).contains('\u{25ef}'), "{end}");
    }
    let no_blank = Subagents {
        blank: false,
        ..Subagents::of(2)
    };
    let no_main = Subagents {
        main: false,
        ..Subagents::of(2)
    };
    let junk = join(&agents(2), &lines(&["junk"]));
    for bad in [no_blank.rows(), no_main.rows(), junk] {
        assert_ne!(last_row(&join(&body(MANY), &bad)), MANY);
    }
}

#[test]
fn neg_a_dialog_end_changes_nothing_for_a_screen_that_is_not_one() {
    let idle = join(
        &lines(&["transcript line", BOX[0], BOX[1], PLAN]),
        &agents(2),
    );
    assert_eq!(footer_of(&idle), mode(Mode::Plan));
    assert_eq!(last_row(&idle), PLAN);
    let prompt = lines(&[
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. No",
        "Esc to cancel",
    ]);
    let options = prompt_parts(&window(&prompt)).map(|p| p.options.len());
    assert_eq!(options, Some(2));
}

// M17.

const UD: &str = "\u{2191}/\u{2193}";
const M: &str = "\u{b7}";

fn full() -> String {
    format!(
        "Enter to select {M} {UD} to navigate {M} n to add notes {M} Tab to switch questions {M} \
         Esc to cancel"
    )
}

fn open() -> String {
    full().replace(
        "Esc to cancel",
        "ctrl+g to edit in Vim \u{b7} Esc to cancel",
    )
}

fn wrap80() -> Vec<String> {
    vec![
        format!(
            "Enter to select {M} {UD} to navigate {M} n to add notes {M} Tab to switch questions {M}"
        ),
        "Esc to cancel".to_owned(),
    ]
}

fn wrap52() -> Vec<String> {
    vec![
        format!("Enter to select {M} {UD} to navigate {M} n to add notes {M}"),
        format!("Tab to switch questions {M} Esc to cancel"),
    ]
}

fn three() -> Vec<String> {
    vec![
        "Enter to select \u{b7}".to_owned(),
        format!("{UD} to navigate {M} n to add notes {M} Tab to"),
        "switch questions \u{b7} Esc to cancel".to_owned(),
    ]
}

fn rule() -> String {
    "\u{2500}".repeat(30)
}

/// Some transcript, a blank row, the Chat row, a blank row, the footer rows.
fn screen(foot: &[String]) -> Vec<String> {
    let top = lines(&[
        "transcript line",
        "Pick a shape",
        "",
        "  Chat about this",
        "",
    ]);
    join(&top, foot)
}

/// `ask_footer_rows` of the screen's last row.
fn rows_of(foot: &[String]) -> usize {
    let texts = screen(foot);
    ask_footer_rows(&texts, texts.len() - 1)
}

fn ends_dialog(texts: &[String], k: usize) -> bool {
    texts.get(..=k).is_some_and(crate::footer::ends_dialog)
}

#[test]
fn pos_the_footer_takes_the_notes_and_tab_hints_in_order() {
    let notes =
        format!("Enter to select {M} {UD} to navigate {M} n to add notes {M} Esc to cancel");
    for row in [full(), open(), notes, MANY.to_owned()] {
        assert!(is_dialog_end(&row), "{row}");
    }
}

#[test]
fn neg_hints_in_another_order_or_repeated_do_not_match() {
    let start = format!("Enter to select {M} {UD} to navigate");
    for row in [
        format!("{start} {M} Tab to switch questions {M} n to add notes {M} Esc to cancel"),
        format!("{start} {M} n to add notes {M} n to add notes {M} Esc to cancel"),
        format!("{start} {M} n to add notes {M} press q {M} Esc to cancel"),
        format!("Enter to select {M} n to add notes {M} {UD} to navigate {M} Esc to cancel"),
        format!("{M} n to add notes {M} Tab to switch questions"),
    ] {
        assert!(!is_dialog_end(&row), "{row}");
    }
}

#[test]
fn neg_rule_rows_under_the_editor_hint_are_no_wrapped_footer() {
    let insert = format!(
        "-- INSERT -- {M} Enter to select {M} Tab/Arrow keys to navigate {M} ctrl+g to edit in Vim"
    );
    assert!(!is_dialog_end(&format!("{insert} {} {}", rule(), rule())));
    assert!(!is_dialog_end(&format!("{insert} {}", rule())));
    assert!(is_dialog_end(&insert));
    let texts = join(&screen(&[insert]), &[rule(), rule()]);
    let k = texts.len() - 1;
    assert_eq!(ask_footer_rows(&texts, k), 0);
    assert_eq!(ask_footer_rows(&texts, k - 2), 1);
    let one = &texts[..k];
    assert_eq!(ask_footer_rows(one, k - 2), 1);
    assert_eq!(ask_footer_rows(one, k - 1), 0);
}

#[test]
fn pos_footers_of_one_two_and_three_rows_are_counted() {
    assert_eq!(rows_of(&[full()]), 1);
    assert_eq!(rows_of(&wrap80()), 2);
    assert_eq!(rows_of(&wrap52()), 2);
    assert_eq!(rows_of(&three()), 3);
    assert_eq!(rows_of(&[open()]), 1);
    assert_eq!(ask_footer_rows(&wrap80(), 1), 2);
}

#[test]
fn neg_a_gap_an_indent_a_fourth_row_or_another_join_is_no_footer() {
    let [first, tail] = [wrap80()[0].clone(), wrap80()[1].clone()];
    assert_eq!(rows_of(&[first.clone(), String::new(), tail.clone()]), 0);
    assert_eq!(rows_of(&[first.clone(), format!("  {tail}")]), 0);
    assert_eq!(rows_of(&[format!(" {first}"), tail]), 0);
    let touching = join(&lines(&["transcript line", "  Chat about this"]), &wrap80());
    assert_eq!(ask_footer_rows(&touching, touching.len() - 1), 0);
    let four = lines(&[
        "Enter to select \u{b7}",
        &format!("{UD} to navigate \u{b7}"),
        "n to add notes \u{b7} Tab to switch",
        "questions \u{b7} Esc to cancel",
    ]);
    assert_eq!(rows_of(&four), 0);
    assert_eq!(rows_of(&[first, "Esc to cancel please".to_owned()]), 0);
    assert_eq!(rows_of(&lines(&["Esc to cancel"])), 0);
    assert_eq!(ask_footer_rows(&[], 3), 0);
    for k in [99, usize::MAX] {
        assert_eq!(ask_footer_rows(&screen(&[full()]), k), 0, "{k}");
    }
}

#[test]
fn pos_the_last_row_of_a_wrapped_footer_ends_a_dialog() {
    for foot in [wrap80(), wrap52(), three(), vec![full()]] {
        let texts = screen(&foot);
        assert!(ends_dialog(&texts, texts.len() - 1), "{foot:?}");
    }
    for end in [MANY, "  2. Cancel", PLAN_END] {
        assert!(ends_dialog(&lines(&[end]), 0), "{end}");
    }
}

#[test]
fn neg_a_part_of_a_wrapped_footer_ends_no_dialog() {
    let texts = screen(&wrap80());
    assert!(!ends_dialog(&texts, texts.len() - 2));
    let tail = screen(&lines(&["Esc to cancel"]));
    assert!(!ends_dialog(&tail, tail.len() - 1));
    let gap = screen(&[wrap80()[0].clone(), String::new(), wrap80()[1].clone()]);
    assert!(!ends_dialog(&gap, gap.len() - 1));
    assert!(!ends_dialog(&screen(&[full()]), 99));
    assert!(!ends_dialog(&[], 0));
}

#[test]
fn pos_a_list_or_a_rule_under_a_wrapped_footer_is_cut() {
    for foot in [wrap80(), wrap52(), three()] {
        let last = foot.last().cloned().unwrap_or_default();
        let rows = join(&screen(&foot), &agents(2));
        assert_eq!(end_row(&rows), last);
        let ruled = join(&screen(&foot), &[format!("{} demo \u{2500}", rule())]);
        assert_eq!(end_row(&ruled), last);
        assert_eq!(last_row(&ruled), last);
        assert_eq!(footer_of(&ruled), Footer::Unknown);
    }
}

#[test]
fn neg_a_broken_wrapped_footer_cuts_nothing_under_it() {
    let [first, tail] = [wrap80()[0].clone(), wrap80()[1].clone()];
    let rule_row = vec![format!("{} demo \u{2500}", rule())];
    for foot in [
        vec![first.clone(), String::new(), tail.clone()],
        vec![first, format!("  {tail}")],
    ] {
        for under in [agents(2), rule_row.clone()] {
            let rows = join(&screen(&foot), &under);
            assert_eq!(footer_end(&rows), rows.len(), "{foot:?}");
        }
    }
    let touching = join(
        &lines(&["transcript line", "  Chat about this"]),
        &join(&wrap80(), &rule_row),
    );
    assert_eq!(footer_end(&touching), touching.len());
}

#[test]
fn neg_a_wrapped_footer_is_no_permission_prompt() {
    let prompt = lines(&["Do you want to proceed?", "\u{276f} 1. Yes", "  2. No", ""]);
    for rows in [
        screen(&wrap80()),
        screen(&wrap52()),
        join(&prompt, &wrap80()),
    ] {
        assert!(prompt_parts(&window(&rows)).is_none(), "{rows:?}");
    }
}
