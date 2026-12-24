//! M9: the subagent list below the footer.

use super::builders::{Agent, Subagents, agent, agents};
use super::{AUTO, BOX, MANUAL, PLAN, join, last_row, lines, mode};
use crate::footer::last_non_blank;
use crate::mode::{Footer, Mode, footer_of};

const STATUS: &str = "  Haiku 5.5  acme-api  master";
const BUSY: &str = "\u{23f8} manual mode on \u{b7} esc to interrupt \u{b7} \u{2193} to manage";

pub(super) fn head(footer: &str) -> Vec<String> {
    lines(&["transcript line", BOX[0], BOX[1], STATUS, footer])
}

fn labelled(labels: &[&str]) -> Vec<String> {
    Subagents {
        agents: labels.iter().map(|label| agent(label)).collect(),
        ..Subagents::of(0)
    }
    .rows()
}

#[test]
fn pos_the_mode_is_read_through_the_block() {
    for n in [1, 2] {
        let rows = join(&head(AUTO), &agents(n));
        assert_eq!(footer_of(&rows), mode(Mode::Auto), "{n} agents");
    }
    let tasks = format!("{AUTO} (shift+tab to cycle) \u{b7} /tasks to see subagents");
    let insert = format!("-- INSERT -- {PLAN}");
    for (footer, n, want) in [
        (BUSY, 2, Mode::Manual),
        (tasks.as_str(), 1, Mode::Auto),
        (insert.as_str(), 2, Mode::Plan),
    ] {
        let rows = join(&head(footer), &agents(n));
        assert_eq!(footer_of(&rows), mode(want), "{footer}");
    }
    let two = Subagents {
        agents: vec![
            Agent {
                elapsed: "0s",
                tokens: None,
                ..agent("List project files")
            },
            Agent {
                elapsed: "1m 11s",
                tokens: Some("\u{2191} 50"),
                ..agent("Count lines")
            },
        ],
        ..Subagents::of(0)
    };
    assert_eq!(footer_of(&join(&head(AUTO), &two.rows())), mode(Mode::Auto));
}

#[test]
fn pos_the_captured_shapes_of_the_block_are_read_through() {
    let narrow = Subagents {
        cols: 60,
        agents: vec![
            Agent {
                elapsed: "19s",
                ..agent("Grep the demo project o\u{2026}")
            },
            Agent {
                elapsed: "2h 3m 4s",
                tokens: Some("\u{2193} 1.2m"),
                ..agent("x")
            },
            Agent {
                elapsed: "3m",
                tokens: Some("\u{2191} 300"),
                ..agent("y")
            },
        ],
        ..Subagents::of(0)
    };
    let more = |n, more| Subagents {
        more,
        ..Subagents::of(n)
    };
    for block in [narrow, more(5, 3), more(1, 12)] {
        let rows = join(&head(AUTO), &block.rows());
        assert_eq!(footer_of(&rows), mode(Mode::Auto));
    }
}

#[test]
fn pos_every_reader_of_the_footer_row_sees_the_footer() {
    let block = Subagents {
        more: 2,
        ..Subagents::of(2)
    };
    let rows = join(&join(&head(AUTO), &block.rows()), &lines(&["", ""]));
    assert_eq!(last_non_blank(&rows, 2), [STATUS, AUTO]);
    assert_eq!(last_row(&rows), AUTO);
}

#[test]
fn pos_the_bash_footer_and_the_vim_prefix_are_read_through_the_block() {
    let rows = lines(&[BOX[0], BOX[1], "-- INSERT -- ! for shell mode"]);
    assert_eq!(footer_of(&join(&rows, &agents(1))), Footer::Shell);
}

#[test]
fn pos_a_label_shaped_like_a_footer_or_a_rule_is_only_a_label() {
    let rule = "\u{2500}".repeat(40);
    for label in [
        AUTO,
        MANUAL,
        rule.as_str(),
        "  \u{23fa} main",
        "Esc to cancel",
        "-- INSERT --",
        "bypass permissions on",
    ] {
        let two = join(&head(PLAN), &labelled(&[label, label]));
        assert_eq!(footer_of(&two), mode(Mode::Plan), "{label}");
        let one = join(&head(PLAN), &labelled(&[label]));
        assert_eq!(last_row(&one), PLAN, "{label}");
    }
}

#[test]
fn neg_a_footer_label_fakes_nothing_without_a_mode_line_above_the_block() {
    for above in [
        "Esc to cancel",
        "? for shortcuts",
        "  some dialog row",
        "1. Yes",
    ] {
        let rows = join(
            &lines(&["Do you want to proceed?", above]),
            &labelled(&[AUTO]),
        );
        assert_eq!(footer_of(&rows), Footer::Unknown, "{above}");
        assert!(last_row(&rows).contains('\u{25ef}'), "{above}");
    }
}

/// The block of two agents with one change.
fn with(change: fn(&mut Vec<String>)) -> Vec<String> {
    let mut rows = agents(2);
    change(&mut rows);
    rows
}

/// Blocks with a missing, extra or changed row around the agent rows.
fn broken_frames() -> Vec<(&'static str, Vec<String>)> {
    let without_blank = Subagents {
        blank: false,
        ..Subagents::of(2)
    };
    let without_main = Subagents {
        main: false,
        ..Subagents::of(2)
    };
    vec![
        ("no blank row", without_blank.rows()),
        ("no main row", without_main.rows()),
        ("junk for the blank row", with(|r| r[0] = "junk".into())),
        ("two blank rows", join(&lines(&[""]), &agents(2))),
        ("a blank row inside", with(|r| r.insert(2, String::new()))),
        ("junk after", with(|r| r.push("junk".into()))),
        ("junk inside", with(|r| r.insert(2, "junk".into()))),
        (
            "main with a suffix",
            with(|r| r[1] = "  \u{23fa} main (selected)".into()),
        ),
        ("main indented", with(|r| r[1] = "    \u{23fa} main".into())),
    ]
}

/// Blocks with wrong agent or overflow rows.
fn broken_rows() -> Vec<(&'static str, Vec<String>)> {
    let over = |n, more| {
        Subagents {
            more,
            ..Subagents::of(n)
        }
        .rows()
    };
    vec![
        ("no agent rows", agents(0)),
        ("overflow without agents", over(0, 2)),
        (
            "overflow before an agent",
            with(|r| r.insert(2, "  \u{2193} 2 more".into())),
        ),
        (
            "an up arrow overflow",
            with(|r| r.push("  \u{2191} 2 more".into())),
        ),
        ("two overflow rows", {
            let mut rows = over(2, 2);
            rows.push("  \u{2193} 2 more".into());
            rows
        }),
        (
            "agent glyph",
            with(|r| r[2] = "  \u{25cf} Explore  A  5s".into()),
        ),
        (
            "agent indent",
            with(|r| r[2] = " \u{25ef} Explore  A  5s".into()),
        ),
        (
            "no two spaces after the type",
            with(|r| {
                r.truncate(2);
                r.push("  \u{25ef} Explore A  5s".into());
            }),
        ),
        (
            "a wrapped label",
            with(|r| {
                r.truncate(2);
                r.push("  \u{25ef} Explore  A very long label that wrapped".into());
                r.push("  onto a second row  5s".into());
            }),
        ),
    ]
}

#[test]
fn neg_only_the_captured_shape_of_the_block_is_left_out() {
    for (name, extra) in broken_frames().into_iter().chain(broken_rows()) {
        let rows = join(&head(AUTO), &extra);
        assert_eq!(footer_of(&rows), Footer::Unknown, "{name}");
        assert_ne!(last_row(&rows), AUTO, "{name}");
    }
}

#[test]
fn neg_junk_or_a_block_under_another_row_stays_unknown() {
    let junk = join(&head(AUTO), &lines(&["", "junk"]));
    let main = lines(&[BOX[0], BOX[1], "main \u{2713}", ""]);
    let two_up = lines(&[AUTO, "status line"]);
    for rows in [junk, join(&main, &agents(1)), join(&two_up, &agents(1))] {
        assert_eq!(footer_of(&rows), Footer::Unknown, "{rows:?}");
    }
}

#[test]
fn neg_a_block_with_no_row_above_it_is_not_left_out() {
    assert_eq!(footer_of(&agents(1)), Footer::Unknown);
    assert_eq!(footer_of(&join(&lines(&[""]), &agents(1))), Footer::Unknown);
    assert_eq!(last_non_blank(&agents(1), 1).len(), 1);
}
