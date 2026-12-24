//! The cases of the brief, and the port of `test/turn.test.js`.

mod spinner;

use super::{footer_hint, turn_running};
use crate::fixture::subagents::{Agent, Subagents, agents};
use crate::fixture::{BoxFixture, row, screen};
use crate::screen::Screen;

const SPIN: &str = "\u{273b} Thinking\u{2026} (12s \u{b7} esc to interrupt)";
const HINT: &str = "\u{23f5}\u{23f5} auto mode on (shift+tab to cycle) \u{b7} esc to interrupt";
const MANUAL: &str = "\u{23f8} manual mode on";

/// A running turn above the box and one in the footer, for the hostile corpus.
pub(crate) fn corpus_screens() -> Vec<Screen> {
    vec![Turn::above(&[SPIN]).screen(), Turn::footer(HINT).screen()]
}

/// `above` rows, then the empty box with a suggestion, the status row and the footer, then
/// `below` rows. The box's top rule is row `above.len()`.
#[derive(Clone, Default)]
struct Turn {
    above: Vec<String>,
    footer: Option<String>,
    insert: bool,
    below: Vec<String>,
}

impl Turn {
    fn above(rows: &[&str]) -> Self {
        Self {
            above: rows.iter().map(|&r| r.to_owned()).collect(),
            ..Self::default()
        }
    }

    fn footer(text: &str) -> Self {
        Self {
            footer: Some(text.to_owned()),
            ..Self::default()
        }
    }

    fn screen(&self) -> Screen {
        let (boxed, (col, at)) = BoxFixture {
            ghost: Some("run the tests in acme-api".to_owned()),
            footer: self.footer.clone(),
            insert: self.insert,
            ..BoxFixture::default()
        }
        .rows();
        let mut rows: Vec<_> = self.above.iter().map(|r| row(r)).collect();
        let at = at + u16::try_from(rows.len()).unwrap();
        rows.extend(boxed);
        rows.extend(self.below.iter().map(|r| row(r)));
        screen(120, rows, Some((col, at)))
    }

    fn hint(&self) -> bool {
        footer_hint(&self.screen().texts())
    }

    fn running(&self) -> bool {
        turn_running(&self.screen())
    }
}

#[test]
fn pos_a_spinner_row_or_the_footer_hint_is_a_running_turn() {
    assert!(
        Turn::above(&[
            "\u{273b} Kneading\u{2026} (35m 42s \u{b7} \u{2193} 103.3k tokens)",
            ""
        ])
        .running()
    );
    assert!(Turn::footer(HINT).running());
}

#[test]
fn neg_a_finished_line_is_no_running_turn() {
    assert!(!Turn::above(&["\u{273b} Worked for 8m 9s \u{b7} done 4:21 PM", ""]).running());
}

#[test]
fn pos_a_survey_does_not_hide_a_spinner() {
    let turn = Turn::above(&[
        SPIN,
        "\u{25cf} How is Claude doing this session? (optional)",
        "  1: Bad    2: Fine   3: Good   0: Dismiss",
        "",
    ]);
    assert!(!turn.hint());
    assert!(turn.running());
}

#[test]
fn pos_the_mode_line_carries_the_interrupt_hint() {
    for footer in [
        HINT,
        "\u{23f8} manual mode on \u{b7} esc to interrupt \u{b7} \u{2193} to manage",
        "\u{23f5}\u{23f5} accept edits on (shift+tab to cycle) \u{b7} esc to interrupt",
        "\u{23f8}\u{a0}manual mode on \u{b7} esc\u{a0}to\u{a0}interrupt",
    ] {
        assert!(Turn::footer(footer).hint(), "{footer}");
    }
    let insert = Turn {
        insert: true,
        ..Turn::footer(HINT)
    };
    assert!(insert.hint(), "vim INSERT prefix");
}

#[test]
fn pos_the_subagent_list_under_the_footer_is_skipped() {
    let turn = Turn {
        below: agents(2),
        ..Turn::footer(HINT)
    };
    assert!(turn.hint());
}

#[test]
fn neg_idle_and_background_footers_have_no_hint() {
    for footer in [
        "\u{23f5}\u{23f5} auto mode on (shift+tab to cycle)",
        MANUAL,
        "\u{23f8} manual mode on \u{b7} 1 shell \u{b7} \u{2193} to manage",
        "\u{23f5}\u{23f5} auto mode on \u{b7} 2 shells \u{b7} /tasks to see subagents \u{b7} \u{2193} to manage",
    ] {
        assert!(!Turn::footer(footer).hint(), "{footer}");
    }
    let insert = Turn {
        insert: true,
        ..Turn::footer(MANUAL)
    };
    assert!(!insert.hint());
}

#[test]
fn neg_a_mention_or_an_agent_label_is_not_the_hint() {
    for footer in [
        "\u{23f8} manual mode on \u{b7} press esc to interrupt later",
        "\u{23f8} manual mode on \u{b7} esc to interrupt!",
        "\u{23f8} manual mode on (esc to interrupt)",
    ] {
        assert!(!Turn::footer(footer).hint(), "{footer}");
    }
    let label = Agent {
        label: "ran \u{b7} esc to interrupt \u{b7} ok".to_owned(),
        elapsed: "5s",
        tokens: None,
    };
    let turn = Turn {
        below: Subagents {
            agents: vec![label],
            ..Subagents::of(0)
        }
        .rows(),
        ..Turn::footer("\u{23f8} manual mode on \u{b7} 1 shell \u{b7} \u{2193} to manage")
    };
    assert!(!turn.hint());
}

#[test]
fn neg_no_rows_and_a_screen_without_a_footer_have_no_hint() {
    for rows in [
        vec![],
        vec![String::new()],
        vec![String::new(), String::new()],
    ] {
        assert!(!footer_hint(&rows), "{rows:?}");
    }
}

#[test]
fn pos_either_marker_is_enough() {
    let spinner = Turn {
        insert: true,
        footer: Some(MANUAL.to_owned()),
        ..Turn::above(&[SPIN, ""])
    };
    let hint = Turn {
        above: vec!["\u{23fa} Working on it".to_owned(), String::new()],
        ..Turn::footer(HINT)
    };
    let both = Turn {
        above: vec![SPIN.to_owned(), String::new()],
        ..Turn::footer(HINT)
    };
    for turn in [spinner, hint, both] {
        assert!(turn.running(), "{:?}", turn.above);
    }
}

#[test]
fn pos_a_spinner_without_the_hint_runs_in_vim_insert() {
    for above in [
        &[
            "\u{273b} Kneading\u{2026} (35m 42s \u{b7} \u{2193} 103.3k tokens)",
            "",
        ][..],
        &[
            "\u{2733} Imagining\u{2026} (11m 41s \u{b7} thinking with xhigh effort)",
            "",
        ],
        &[
            "\u{23fa} Working on it",
            "\u{273b} Thinking\u{2026} (12s)",
            "  \u{23bf}  \u{25fc} Draft the outline",
            "",
        ],
    ] {
        let turn = Turn {
            insert: true,
            footer: Some(MANUAL.to_owned()),
            ..Turn::above(above)
        };
        assert!(!turn.hint(), "no hint in vim INSERT");
        assert!(turn.running(), "{above:?}");
    }
}

#[test]
fn neg_the_finished_line_and_background_rows_are_not_running() {
    let vim = |turn: Turn, footer: &str| Turn {
        insert: true,
        footer: Some(footer.to_owned()),
        ..turn
    };
    let cases = [
        vim(
            Turn::above(&["\u{273b} Worked for 8m 9s \u{b7} done 4:21 PM", ""]),
            MANUAL,
        ),
        vim(
            Turn::above(&[
                "\u{25ef} general-purpose  Summarize the notes\u{2026} (12s)",
                "",
            ]),
            MANUAL,
        ),
        vim(
            Turn::above(&[
                "\u{273b} Crunched for 3s \u{b7} done 4:43 PM \u{b7} 1 shell still running",
                "",
            ]),
            "\u{23f8} manual mode on \u{b7} waiting on 1 shell \u{b7} \u{2193} to manage",
        ),
        vim(
            Turn {
                below: agents(2),
                ..Turn::above(&[""])
            },
            "\u{23f8} manual mode on \u{b7} 2 shells \u{b7} \u{2193} to manage",
        ),
    ];
    for turn in cases {
        assert!(!turn.running(), "{:?}", turn.above);
    }
}

#[test]
fn neg_idle_and_background_work_after_the_turn_are_not_running() {
    let shell = "\u{23f8} manual mode on \u{b7} 1 shell \u{b7} \u{2193} to manage";
    let cases = [
        Turn::above(&["\u{23fa} Done", ""]),
        Turn {
            footer: Some(shell.to_owned()),
            ..Turn::above(&[
                "\u{273b} Crunched for 3s \u{b7} done 4:43 PM \u{b7} 1 shell still running",
                "",
            ])
        },
        Turn {
            footer: Some(shell.to_owned()),
            below: agents(1),
            ..Turn::above(&["\u{273b} Waiting for 1 background agent to finish", ""])
        },
        Turn {
            footer: Some(MANUAL.to_owned()),
            insert: true,
            below: Subagents {
                more: 2,
                ..Subagents::of(3)
            }
            .rows(),
            ..Turn::above(&[""])
        },
    ];
    for turn in cases {
        assert!(!turn.running(), "{:?}", turn.above);
    }
}
