//! D13 and D14: the subagent list below the footer, and the survey that takes the digits.

use super::support::{Claude, Drawn, boxed, open, said, text_of, txt};
use crate::draft::{BoxMode, Draft, DraftText, draft};
use crate::fixture::subagents::{Subagents, agent};

const BUSY: &str = "\u{23f8} manual mode on \u{b7} esc to interrupt \u{b7} \u{2193} to manage";

fn with_rows(claude: &Claude, rows: &[String]) -> Drawn {
    let mut drawn = claude.drawn();
    drawn.rows.extend(rows.iter().map(|row| txt(row)));
    drawn
}

/// The screen with Claude's subagent list below its footer.
fn tree(claude: &Claude, list: &Subagents) -> Drawn {
    with_rows(claude, &list.rows())
}

fn read_tree(claude: &Claude, list: &Subagents) -> Option<Draft> {
    draft(&tree(claude, list).screen())
}

fn of(n: usize) -> Subagents {
    Subagents::of(n)
}

// D13: the subagent list.

#[test]
fn pos_the_box_reads_through_a_list_of_one_or_two_agents_as_without_it() {
    let insert = Claude {
        insert: true,
        ..boxed(&["hello"])
    };
    let ghost = Claude {
        ghost: Some(" there".to_owned()),
        ..boxed(&["hello"])
    };
    for claude in [
        boxed(&[""]),
        boxed(&["hello"]),
        boxed(&["line one", "line two"]),
        insert,
        ghost,
    ] {
        let bare = open(&claude);
        for n in [1, 2] {
            assert_eq!(read_tree(&claude, &of(n)), Some(bare.clone()), "{n} agents");
        }
    }
}

#[test]
fn pos_text_reads_while_the_list_shows_with_busy_and_tasks_footers() {
    let busy = Claude {
        footer: Some(BUSY),
        ..boxed(&["draft text here"])
    };
    let shown = read_tree(&busy, &of(2)).expect("a box");
    assert_eq!(shown.text, DraftText::Text("draft text here".into()));
    assert!(shown.cursor_at_end);
    let tasks = Claude {
        footer: Some(
            "\u{23f5}\u{23f5} auto mode on (shift+tab to cycle) \u{b7} /tasks to see subagents",
        ),
        ..boxed(&["x"])
    };
    assert_eq!(said(&read_tree(&tasks, &of(1)).expect("a box")), "x");
    let narrow = Claude {
        cols: 60,
        ..boxed(&["narrow"])
    };
    let mut list = of(0);
    list.cols = 60;
    list.agents = vec![agent("Grep the demo project o\u{2026}")];
    list.agents[0].elapsed = "19s";
    assert_eq!(said(&read_tree(&narrow, &list).expect("a box")), "narrow");
    let mut many = of(5);
    many.more = 3;
    assert_eq!(said(&read_tree(&boxed(&["x"]), &many).expect("a box")), "x");
}

#[test]
fn pos_a_bash_box_reads_through_the_list() {
    let claude = Claude {
        bash: true,
        ..boxed(&["echo hi"])
    };
    let shown = read_tree(&claude, &of(1)).expect("a box");
    assert_eq!(shown.mode, BoxMode::Bash);
    assert_eq!(said(&shown), "echo hi");
}

#[test]
fn pos_the_live_reader_gets_the_draft_while_the_list_shows() {
    let claude = Claude {
        insert: true,
        ..boxed(&["sync me"])
    };
    let shown = read_tree(&claude, &of(2)).expect("a box");
    assert_eq!(said(&shown), "sync me");
    assert!(shown.cursor_at_end);
    assert_eq!(
        shown.sig,
        Some(super::support::sig_of("text", "prompt", "sync me"))
    );
    let empty = read_tree(&boxed(&[""]), &of(1)).expect("a box");
    assert_eq!(empty.text, DraftText::Empty);
}

#[test]
fn neg_a_label_shaped_like_a_footer_or_a_rule_is_neither() {
    let rule = "\u{2500}".repeat(40);
    for label in [
        "\u{23f5}\u{23f5} auto mode on",
        "\u{23f8} manual mode on",
        rule.as_str(),
        "! for shell mode",
    ] {
        let mut list = of(0);
        list.agents = vec![agent(label), agent(label)];
        let claude = boxed(&["hello"]);
        assert_eq!(read_tree(&claude, &list), Some(open(&claude)), "{label}");
        let dialog = Claude {
            footer: Some("? for shortcuts"),
            ..boxed(&["hello"])
        };
        assert_eq!(read_tree(&dialog, &list), None, "{label}");
    }
}

#[test]
fn pos_an_agent_row_without_an_elapsed_time_is_still_an_agent_row() {
    let claude = boxed(&["hello"]);
    let bare = open(&claude);
    let mut list = of(0);
    list.agents = vec![agent("a")];
    list.agents[0].elapsed = "soon";
    assert_eq!(read_tree(&claude, &list), Some(bare.clone()));
    let mut drawn = tree(&claude, &of(1));
    drawn
        .rows
        .insert(drawn.rows.len() - 1, txt("  \u{25ef} Explore  a"));
    assert_eq!(draft(&drawn.screen()), Some(bare.clone()));
    let mut live = tree(&claude, &of(1));
    let row = format!(
        "{:64}",
        "  \u{25ef} general-purpose  Closing a browser session"
    );
    *live.rows.last_mut().expect("a row") = txt(&row);
    assert_eq!(draft(&live.screen()), Some(bare));
}

#[test]
fn neg_a_list_that_is_not_the_captured_shape_leaves_the_footer_unknown() {
    let claude = boxed(&["hello"]);
    let mut none = of(1);
    none.blank = false;
    let mut mainless = of(1);
    mainless.main = false;
    for list in [none, mainless, of(0)] {
        assert_eq!(read_tree(&claude, &list), None);
    }
    let mut junk = tree(&claude, &of(1));
    junk.rows.push(txt("junk below the list"));
    assert_eq!(draft(&junk.screen()), None);
    for row in [
        "  \u{25cf} Explore  a",
        " \u{25ef} Explore  a",
        "   \u{25ef} Explore  a",
        "  \u{25ef} Explore a",
        "  \u{25ef} Explore  ",
        "  \u{25ef} Explore",
        "  \u{25ef}  a",
        "  \u{25ef} Explore two  a",
    ] {
        let mut drawn = tree(&claude, &of(1));
        let at = drawn.rows.len() - 1;
        drawn.rows.insert(at, txt(row));
        assert_eq!(draft(&drawn.screen()), None, "{row:?}");
    }
    let mut bare = claude.drawn();
    bare.rows.push(txt("junk below the footer"));
    assert_eq!(draft(&bare.screen()), None);
}

// D14: the survey.

const SURVEY: [&str; 2] = [
    "\u{25cf} How is Claude doing this session? (optional)",
    "  1: Bad    2: Fine    3: Good    0: Dismiss",
];

/// The screen with these rows between the lower rule and the status line.
fn below(claude: &Claude, rows: &[&str]) -> Drawn {
    let mut drawn = claude.drawn();
    let at = drawn.rows.len() - 2;
    drawn.rows.splice(at..at, rows.iter().map(|row| txt(row)));
    drawn
}

fn parse(claude: &Claude, rows: &[&str]) -> Option<Draft> {
    draft(&below(claude, rows).screen())
}

#[test]
fn neg_no_box_with_the_survey_below_it_for_empty_text_and_digit_drafts() {
    for line in ["", "hello", "1 fix the bug", "0"] {
        assert_eq!(parse(&boxed(&[line]), &SURVEY), None, "{line:?}");
    }
    assert_eq!(parse(&boxed(&["x"]), &SURVEY[..1]), None);
    assert_eq!(parse(&boxed(&["x"]), &SURVEY[1..]), None);
}

#[test]
fn neg_no_box_with_a_survey_row_above_or_in_the_footer_rows() {
    for row in [
        "How is Claude doing this session? (optional)",
        "1: Bad    2: Fine    3: Good    0: Dismiss",
    ] {
        let claude = Claude {
            hint: Some(row),
            ..boxed(&["hello"])
        };
        assert_eq!(draft(&claude.screen()), None, "{row}");
    }
    let mut drawn = tree(&boxed(&["hello"]), &of(1));
    let at = drawn.rows.len() - 5;
    drawn.rows.insert(at, txt(SURVEY[1]));
    assert_eq!(draft(&drawn.screen()), None);
    assert_eq!(parse(&boxed(&["1 go"]), &SURVEY), None);
}

#[test]
fn neg_no_box_under_the_row_after_a_rating() {
    let after = [
        "Thanks for the feedback!",
        "(Optional) Press [1] to tell us more \u{b7} /feedback",
    ];
    for line in ["", "hello", "1", "1 fix the bug"] {
        assert_eq!(parse(&boxed(&[line]), &after), None, "{line:?}");
    }
    assert_eq!(parse(&boxed(&["x"]), &after[1..]), None);
    assert_eq!(
        parse(
            &boxed(&["hello"]),
            &["(Optional) Press [1] to tell us more"]
        ),
        None
    );
}

#[test]
fn pos_the_thanks_row_and_prose_that_quotes_the_follow_up_do_not_block() {
    for row in [
        "Thanks for the feedback!",
        "Claude said: (Optional) Press [1] to tell us more",
    ] {
        let shown = parse(&boxed(&["hello"]), &[row]).expect("a box");
        assert_eq!(said(&shown), "hello", "{row}");
    }
    let quoted = "(Optional) Press [1] to tell us more";
    assert_eq!(text_of(&boxed(&[quoted])), quoted);
}

#[test]
fn pos_without_the_survey_rows_the_box_reads_and_quoting_prose_does_not_block() {
    let bare = parse(&boxed(&["hello"]), &[]).expect("a box");
    assert_eq!(said(&bare), "hello");
    let prose = "Claude asked: how is Claude doing this session? and moved on";
    let shown = parse(&boxed(&["hello"]), &[prose]).expect("a box");
    assert_eq!(said(&shown), "hello");
    let typed = "1: Bad    2: Fine    3: Good    0: Dismiss";
    assert_eq!(text_of(&boxed(&[typed])), typed);
}
