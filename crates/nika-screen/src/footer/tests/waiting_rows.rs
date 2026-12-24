//! M10 and M11: waiting, stopped and activity rows of the subagent list.

use super::builders::agents;
use super::subagents::head;
use super::{AUTO, MANUAL, PLAN, join, last_row, lines, mode};
use crate::footer::{footer_end, last_non_blank};
use crate::mode::{Footer, Mode, footer_of};

pub(super) const LIVE: &str =
    "-- INSERT -- \u{23f5}\u{23f5} auto mode on \u{b7} PR #17 \u{b7} 3 shells";
const RUNNING: &str = "  \u{25ef} Explore  Count the lines                                       \
                       3s \u{b7} \u{2193} 36.0k tokens";
const STOPPED: &str = "  \u{25ef} Explore  Read the log                                          \
                       stopped \u{b7} 1m 52s \u{b7} \u{2193} 36.3k tokens";

pub(super) fn pill(n: usize) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{MANUAL} \u{b7} {n} shell{s} \u{b7} \u{2193} to manage")
}

/// The blank row and `main`, then these agent rows.
pub(super) fn list(rows: &[&str]) -> Vec<String> {
    join(&agents(0), &lines(rows))
}

fn waiting_as(label: &str, n: usize, at: &str, kind: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("  \u{25ef} {kind}  waiting on {n} shell{s} \u{b7} {label} \u{b7} since {at}")
}

pub(super) fn waiting_row(label: &str, n: usize) -> String {
    waiting_as(label, n, "4:48 PM", "general-purpose")
}

pub(super) fn waiting() -> String {
    waiting_row("Tidy the notes", 1)
}

/// The row with Claude's pointer in place of its two spaces.
pub(super) fn pointed(row: &str) -> String {
    row.replacen("  ", "\u{276f} ", 1)
}

pub(super) fn reads_through(rows: &[String], want: Mode, footer: &str, label: &str) {
    assert_eq!(footer_of(rows), mode(want), "{label}");
    assert_eq!(last_row(rows), footer, "{label}");
}

// M10.

#[test]
fn pos_one_waiting_row_is_read_through() {
    for (footer, row, label) in [
        (pill(1), waiting(), "one shell"),
        (pill(2), waiting_row("Tidy the notes", 2), "two shells"),
        (format!("-- INSERT -- {}", pill(1)), waiting(), "vim insert"),
        (pill(12), waiting_row("Tidy the notes", 12), "twelve"),
    ] {
        let rows = join(&head(&footer), &list(&[&row]));
        reads_through(&rows, Mode::Manual, &footer, label);
    }
}

#[test]
fn pos_waiting_running_and_stopped_rows_are_one_block() {
    let first = waiting_as("Sort the files", 1, "4:48 PM", "Explore");
    let block = list(&[
        &first,
        RUNNING,
        STOPPED,
        "  \u{25ef} Explore  Sum the rows  stopped \u{b7} 57s",
        "  \u{2193} 2 more",
    ]);
    let rows = join(&head(&pill(2)), &block);
    reads_through(&rows, Mode::Manual, &pill(2), "mixed block");
    assert_eq!(footer_end(&rows), 5);
}

#[test]
fn pos_the_hover_pointer_sits_on_one_waiting_row_at_most() {
    for at in ["1:05 AM", "9:59 AM", "12:00 PM", "11:30 PM"] {
        let row = waiting_as("Tidy the notes", 1, at, "general-purpose");
        let rows = join(&head(&pill(1)), &list(&[&row]));
        reads_through(&rows, Mode::Manual, &pill(1), at);
    }
    let one = join(&head(&pill(1)), &list(&[&pointed(&waiting())]));
    reads_through(&one, Mode::Manual, &pill(1), "pointer");
    let other = pointed(&waiting_row("Other", 1));
    let two = list(&[&pointed(&waiting()), &other]);
    assert_eq!(footer_of(&join(&head(&pill(1)), &two)), Footer::Unknown);
}

#[test]
fn pos_a_label_of_a_waiting_row_is_only_a_label() {
    let rule = "\u{2500}".repeat(30);
    for label in [
        "Grep the demo project o\u{2026}",
        AUTO,
        MANUAL,
        rule.as_str(),
        "  \u{23fa} main",
        "Esc to cancel",
        "x \u{b7} since 1:00 AM",
        "sleeps 5s",
        "-- INSERT --",
    ] {
        let block = list(&[&waiting_row(label, 1), &waiting_row(label, 2)]);
        let rows = join(&head(&pill(1)), &block);
        reads_through(&rows, Mode::Manual, &pill(1), label);
    }
}

#[test]
fn pos_elapsed_tokens_and_stopped_rows_are_read_as_before() {
    let pointer = pointed(STOPPED);
    for row in [
        "  \u{25ef} Explore  Count the lines                    0s",
        RUNNING,
        STOPPED,
        "  \u{25ef} Explore  Sum the rows  stopped \u{b7} 57s",
        pointer.as_str(),
    ] {
        let rows = join(&head(&pill(1)), &list(&[row]));
        reads_through(&rows, Mode::Manual, &pill(1), row);
    }
    let footers = [
        pill(1),
        pill(3),
        format!("{MANUAL} \u{b7} 2 shells \u{b7} enter to view tasks"),
        format!("{MANUAL} \u{b7} esc to interrupt \u{b7} \u{2193} to manage"),
        format!("-- INSERT -- {MANUAL} \u{b7} 1 shell"),
    ];
    for footer in footers {
        let rows = join(&head(&footer), &list(&[RUNNING]));
        reads_through(&rows, Mode::Manual, &footer, &footer);
    }
}

#[test]
fn neg_a_row_that_only_looks_like_an_agent_row_is_no_row() {
    let row = waiting();
    let one_space = "  \u{25ef} general-purpose waiting on 1 shell \u{b7} Tidy the notes";
    let spaced = "  \u{25ef} general purpose  waiting on 1 shell \u{b7} Tidy the notes";
    let glyph = row.replace('\u{25ef}', "\u{25cf}");
    let four = format!("  {row}");
    for (name, extra) in [
        ("one space after the type", vec![one_space]),
        ("a type with a space", vec![spaced]),
        ("another glyph", vec![glyph.as_str()]),
        ("indent of one", vec![row.get(1..).unwrap_or_default()]),
        ("indent of four", vec![four.as_str()]),
        (
            "the text on a second row",
            vec![
                "  \u{25ef} general-purpose  waiting on 1 shell \u{b7} Tidy the notes",
                "  \u{b7} since 4:48 PM",
            ],
        ),
    ] {
        let rows = join(&head(&pill(1)), &list(&extra));
        assert_eq!(footer_of(&rows), Footer::Unknown, "{name}");
        assert_ne!(last_row(&rows), pill(1), "{name}");
    }
}

#[test]
fn neg_a_waiting_row_does_not_weaken_the_other_gates() {
    let row = waiting();
    let block = list(&[&row]);
    let with = |change: &dyn Fn(&mut Vec<String>)| {
        let mut rows = block.clone();
        change(&mut rows);
        rows
    };
    let bad = [
        ("no blank row", with(&|r| drop(r.remove(0)))),
        ("no main row", with(&|r| drop(r.remove(1)))),
        ("junk for the blank row", with(&|r| r[0] = "junk".into())),
        ("junk after", with(&|r| r.push("junk".into()))),
        ("junk inside", with(&|r| r.insert(2, "junk".into()))),
        ("a blank row inside", with(&|r| r.insert(2, String::new()))),
        ("a row before main", with(&|r| r.swap(1, 2))),
    ];
    for (name, extra) in bad {
        let rows = join(&head(&pill(1)), &extra);
        assert_eq!(footer_of(&rows), Footer::Unknown, "{name}");
        assert_ne!(last_row(&rows), pill(1), "{name}");
    }
    for above in [
        "Esc to cancel",
        "? for shortcuts",
        "  some dialog row",
        "2 shells \u{b7} \u{2193} to manage",
    ] {
        let rows = join(&lines(&["Do you want to proceed?", above]), &block);
        assert_eq!(footer_of(&rows), Footer::Unknown, "{above}");
        assert!(last_row(&rows).contains('\u{25ef}'), "{above}");
    }
}

#[test]
fn neg_the_cut_leaves_the_mode_of_a_bypass_footer() {
    let rows = join(
        &head(&pill(1)),
        &list(&[&waiting_row("bypass the checks", 1)]),
    );
    assert_eq!(footer_of(&rows), mode(Mode::Manual));
    let real = join(
        &head("bypass permissions on \u{b7} 1 shell"),
        &list(&[&waiting()]),
    );
    assert_eq!(footer_of(&real), mode(Mode::BypassPermissions));
}

// M11.

fn activity(text: &str, kind: &str) -> String {
    format!("  \u{25ef} {kind}  {text}")
}

/// An activity row padded with spaces to `cols`.
pub(super) fn live_row(cols: usize, text: &str) -> String {
    format!("{:<cols$}", activity(text, "general-purpose"))
}

pub(super) fn live() -> String {
    live_row(64, "Closing a browser session")
}

#[test]
fn pos_the_live_shape_of_the_activity_row_is_read_through() {
    for cols in [64, 80, 120] {
        let row = live_row(cols, "Closing a browser session");
        let rows = join(&head(LIVE), &list(&[&row]));
        reads_through(&rows, Mode::Auto, LIVE, &row);
    }
    let bare = activity("Closing a browser session", "general-purpose");
    reads_through(
        &join(&head(LIVE), &list(&[&bare])),
        Mode::Auto,
        LIVE,
        "bare",
    );
    let rows = join(&head(LIVE), &list(&[&live()]));
    assert_eq!(footer_end(&rows), 5);
    assert_eq!(
        last_non_blank(&rows, 2),
        ["  Haiku 5.5  acme-api  master", LIVE]
    );
}

#[test]
fn pos_every_mode_line_reads_alone_and_through_the_block() {
    let tails = [
        " \u{b7} PR #17 \u{b7} 3 shells",
        " \u{b7} 1 shell",
        " \u{b7} PR #17 \u{b7} 12 shells",
        " \u{b7} PR #17",
        " \u{b7} 2 shells \u{b7} \u{2193} to manage",
    ];
    let modes = [
        (AUTO, Mode::Auto),
        (MANUAL, Mode::Manual),
        ("\u{23f5}\u{23f5} accept edits on", Mode::AcceptEdits),
        (PLAN, Mode::Plan),
        ("\u{23f5}\u{23f5} don't ask on", Mode::DontAsk),
        (
            "\u{23f5}\u{23f5} bypass permissions on",
            Mode::BypassPermissions,
        ),
    ];
    for (phrase, want) in modes {
        for prefix in ["", "-- INSERT -- ", "-- NORMAL -- "] {
            for tail in tails {
                let footer = format!("{prefix}{phrase}{tail}");
                assert_eq!(footer_of(&head(&footer)), mode(want), "{footer}");
                let rows = join(&head(&footer), &list(&[&live()]));
                reads_through(&rows, want, &footer, &footer);
            }
        }
    }
}

#[test]
fn pos_several_activity_rows_and_other_forms_are_one_block() {
    let waits = waiting();
    let sorting = live_row(64, "Sorting the notes");
    let opening = live_row(64, "Opening a page");
    let reading = activity("Reading", "Explore");
    let first = pointed(&live());
    let live = live();
    for (name, block) in [
        ("three rows", vec![live.as_str(), &sorting, &opening]),
        ("mixed", vec![&live, &waits, RUNNING, STOPPED, &reading]),
        ("overflow row", vec![&live, &live, "  \u{2193} 4 more"]),
        ("pointer on the first", vec![&first, &live]),
        ("pointer on the last", vec![&live, &first]),
    ] {
        let rows = join(&head(LIVE), &list(&block));
        reads_through(&rows, Mode::Auto, LIVE, name);
    }
}

#[test]
fn pos_the_text_of_an_activity_row_fakes_nothing() {
    let rule = "\u{2500}".repeat(30);
    let long = "x".repeat(200);
    let real = format!("{PLAN} \u{b7} PR #17 \u{b7} 3 shells");
    for text in [
        AUTO,
        MANUAL,
        &rule,
        "\u{23fa} main",
        "Esc to cancel",
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate",
        "x \u{b7} since 1:00 AM",
        "waiting on 1 agent",
        "stopped",
        "3s",
        "1. Yes",
        "-- INSERT --",
        "bypass permissions on",
        "ends with a dot.",
        "a  b  c",
        "Closing a browser session   ",
        "Grep the demo project o\u{2026}",
        &long,
        "\u{c4}\u{d6} \u{65e5}\u{672c}\u{8a9e} \u{1f642}",
    ] {
        let block = list(&[&live_row(64, text), &live_row(64, text)]);
        reads_through(&join(&head(&real), &block), Mode::Plan, &real, text);
    }
}

#[test]
fn pos_the_stricter_forms_of_the_waiting_row_are_only_text() {
    for text in [
        "waiting on 1 shell \u{b7} Tidy the notes",
        "waiting on 1 shell \u{b7} Tidy the notes \u{b7} since 4:48",
        "waiting on 1 shell \u{b7} Tidy the notes \u{b7} since 16:48",
        "waiting on 0 shells \u{b7} Tidy the notes \u{b7} since 4:48 PM",
        "waiting on 1 agent \u{b7} Tidy the notes \u{b7} since 4:48 PM",
        "waiting on 1 shell \u{b7}  \u{b7} since 4:48 PM",
        "Count the lines  tokens",
        "Count the lines  5s and more",
        "Count the lines  5s \u{b7} 23 tokens",
        "Tidy  waiting on 1 shell \u{b7} Tidy the notes \u{b7} since 4:48 PM \u{b7} x",
    ] {
        let rows = join(&head(LIVE), &list(&[&live_row(64, text)]));
        reads_through(&rows, Mode::Auto, LIVE, text);
    }
}
