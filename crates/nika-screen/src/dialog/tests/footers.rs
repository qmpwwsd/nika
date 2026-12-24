//! Port map row G11: the question footer of Claude Code 2.1.328 and its wrapped rows.
//! A step with a preview is read by `preview.rs`; here its strip and footer are read.

use super::fixtures::{
    Ask, COLS, UPDOWN, ask, at, footer_text, read_at, reason, reason_at, step_at, strings,
    with_agents,
};
use super::others::{Preview, preview_footer, pv_52, pv_80, wrap_at};
use crate::dialog::{Dialog, DialogKind, Focus, Reason, Strip, dialog, strip};
use crate::fixture::drawn::through_term;
use crate::prompt::permission_prompt;
use crate::screen::Row;
use crate::text::width;

const HINT_WHILE_OPEN: Option<Dialog> = Some(Dialog::Unreadable {
    kind: Some(DialogKind::Ask),
    reason: Reason::Layout,
});

fn wide_pv() -> Preview {
    Preview::default()
}

fn cases() -> [(&'static str, Preview); 3] {
    [("119", wide_pv()), ("80", pv_80()), ("52", pv_52())]
}

fn strip_at(rows: Vec<Row>, cols: u16) -> Option<Strip> {
    strip(&at(rows, cols))
}

fn shown(rows: Vec<Row>, cols: u16) -> bool {
    dialog(&at(rows, cols)).is_some()
}

fn full_footer() -> &'static str {
    "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} ctrl+g to edit in Vim"
}

/// A plain step whose footer is these rows, focus on the text row.
fn footed(cols: u16, footer: &[&str]) -> Ask {
    Ask {
        cols,
        focus: 4,
        footer: Some(strings(footer)),
        ..ask()
    }
}

#[test]
fn pos_a_preview_step_is_on_screen_and_its_strip_reads() {
    for (name, pv) in cases() {
        let cols = pv.cols;
        let rows = pv.rows();
        assert!(shown(rows.clone(), cols), "{name}");
        assert_eq!(permission_prompt(&at(rows.clone(), cols)), None, "{name}");
        assert!(
            matches!(read_at(rows.clone(), cols), Some(Dialog::Ready(_))),
            "{name}"
        );
        let s = strip_at(rows, cols).expect("no strip");
        let headers: Vec<&str> = s.tabs.iter().map(|t| t.header.as_str()).collect();
        assert_eq!(
            (s.current, headers),
            (1, vec!["Fruit", "Shape", "Size"]),
            "{name}"
        );
        assert!(s.tabs.iter().all(|t| !t.answered), "{name}");
        assert!(s.notes && !s.editing && !s.input, "{name}");
    }
}

#[test]
fn pos_the_strip_follows_the_current_tab_and_marks_on_a_preview_step() {
    let later = Preview {
        current: 2,
        answered: vec![0, 1],
        ..pv_80()
    };
    let s = strip_at(later.rows(), 80).expect("no strip");
    let answered: Vec<bool> = s.tabs.iter().map(|t| t.answered).collect();
    assert_eq!((s.current, answered), (2, vec![true, true, false]));
    let two = Preview {
        current: 0,
        tabs: strings(&["Fruit", "Shape"]),
        ..wide_pv()
    };
    let s = strip_at(two.rows(), 119).expect("no strip");
    assert_eq!(s.tabs.len(), 2);
}

#[test]
fn pos_an_open_notes_footer_that_wraps_is_still_a_question() {
    for named in [true, false] {
        let pv = Preview {
            editing: true,
            named,
            ..pv_80()
        };
        let rows = pv.rows();
        // The hint under an open notes field is no state Claude draws: a question, unreadable.
        assert_eq!(read_at(rows.clone(), 80), HINT_WHILE_OPEN, "named {named}");
        assert!(shown(rows.clone(), 80));
        let s = strip_at(rows.clone(), 80).expect("no strip");
        assert_eq!((s.current, s.editing, s.input), (1, true, false));
        if !named {
            let tail = rows.last().map_or_else(String::new, Row::text);
            assert!(tail.starts_with("ctrl+g to edit in Vim "), "{tail}");
        }
    }
}

#[test]
fn pos_an_agent_list_or_a_session_rule_under_the_wrapped_footer_is_cut() {
    for (name, pv) in cases() {
        let cols = pv.cols;
        assert!(shown(pv.rows(), cols), "{name}: the labelled rule row");
        let listed = with_agents(Preview { named: false, ..pv }.rows(), 2);
        assert!(shown(listed.clone(), cols), "{name}: an agent list");
        assert_eq!(strip_at(listed, cols).map(|s| s.current), Some(1), "{name}");
    }
}

#[test]
fn pos_a_footer_claude_really_wrapped_reads_on_a_plain_step() {
    let wrapped = footed(70, &[full_footer(), "\u{b7} Esc to cancel"]);
    let step = step_at(wrapped.rows(), 70);
    assert_eq!(step.focus, Some(Focus::Option(4)));
    assert_eq!(strip_at(wrapped.rows(), 70).map(|s| s.current), Some(0));
}

#[test]
fn neg_a_gap_an_indent_or_no_blank_row_above_the_footer_is_no_dialog_end() {
    let text = preview_footer(false);
    let parts = wrap_at(&text, 80);
    let (a, b) = (parts[0].clone(), parts[1].clone());
    let with = |footer: Vec<String>| Preview {
        footer: Some(footer),
        ..pv_80()
    };
    let cases = [
        ("gap", with(vec![a.clone(), String::new(), b.clone()])),
        ("indented", with(vec![a.clone(), format!("  {b}")])),
        ("indented first", with(vec![format!(" {a}"), b])),
        (
            "touching",
            Preview {
                gap5: Vec::new(),
                ..pv_80()
            },
        ),
    ];
    for (name, pv) in cases {
        assert_eq!(strip_at(pv.rows(), 80), None, "{name}");
        assert_eq!(dialog(&at(pv.rows(), 80)), None, "{name}");
        assert!(!shown(pv.rows(), 80), "{name}");
    }
}

#[test]
fn neg_four_footer_rows_are_not_a_dialog_end() {
    let four = strings(&[
        "Enter to select \u{b7}",
        "\u{2191}/\u{2193} to navigate \u{b7}",
        "n to add notes \u{b7} Tab to switch",
        "questions \u{b7} Esc to cancel",
    ]);
    let pv = Preview {
        footer: Some(four),
        ..pv_80()
    };
    assert!(!shown(pv.rows(), 80));
}

#[test]
fn neg_a_two_row_footer_that_fits_on_one_row_is_layout_and_no_strip() {
    let fits = Ask {
        footer: Some(strings(&[
            "Enter to select \u{b7} Tab/Arrow keys to navigate",
            "\u{b7} Esc to cancel",
        ])),
        ..ask()
    };
    assert_eq!(reason(fits.rows()), Some(Reason::Layout));
    assert_eq!(strip_at(fits.rows(), COLS), None);
    let pv = Preview {
        footer: Some(strings(&[
            "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} n to add notes",
            "\u{b7} Tab to switch questions \u{b7} Esc to cancel",
        ])),
        ..wide_pv()
    };
    assert!(shown(pv.rows(), 119));
    assert_eq!(strip_at(pv.rows(), 119), None);
    let three = Ask {
        tabs: strings(&["Project"]),
        ..footed(
            40,
            &[
                "-- INSERT -- \u{b7} Enter to select \u{b7}",
                "\u{2191}/\u{2193} to navigate \u{b7} ctrl+g to",
                "edit in Vim",
            ],
        )
    };
    assert_eq!(reason_at(three.rows(), 40), Some(Reason::Layout));
    assert!(shown(three.rows(), 40));
}

#[test]
fn pos_a_footer_wrapped_before_an_emoji_editor_name_has_a_strip_through_a_terminal() {
    let first = "Enter to select \u{b7} Tab/Arrow keys to navigate \u{b7} ctrl+g to edit in";
    // The two emoji take 4 cells: with a space, one more than the row has left.
    let cols = u16::try_from(width(first) + 4).expect("width");
    let wrapped = footed(cols, &[first, "\u{2705}\u{2705} \u{b7} Esc to cancel"]);
    let shown = through_term(&at(wrapped.rows(), cols));
    assert_eq!(strip(&shown).map(|s| s.current), Some(0));
}

#[test]
fn neg_the_wrap_is_proven_only_when_the_next_word_did_not_fit() {
    let row1 = u16::try_from(width(full_footer())).expect("width");
    let at_cols = |cols| {
        reason_at(
            footed(cols, &[full_footer(), "\u{b7} Esc to cancel"]).rows(),
            cols,
        )
    };
    assert_eq!(
        at_cols(row1 + 3),
        Some(Reason::Layout),
        "the first word would have fitted"
    );
    assert_eq!(at_cols(row1 + 2), None);
    assert_eq!(at_cols(row1 + 1), None);
}

#[test]
fn neg_a_footer_that_disagrees_with_itself_is_not_read() {
    let mid = "\u{b7}";
    let notes_with_tab_nav = format!(
        "Enter to select {mid} Tab/Arrow keys to navigate {mid} n to add notes {mid} Esc to cancel"
    );
    let switch_only = format!(
        "Enter to select {mid} {UPDOWN} to navigate {mid} Tab to switch questions {mid} Esc to cancel"
    );
    let insert_with_notes = format!(
        "-- INSERT -- {mid} Enter to select {mid} {UPDOWN} to navigate {mid} n to add notes {mid} Tab to switch questions"
    );
    let one = |text: &str| {
        Preview {
            footer: Some(vec![text.to_owned()]),
            ..wide_pv()
        }
        .rows()
    };
    assert!(
        strip_at(one(&preview_footer(false)), 119).is_some(),
        "control"
    );
    for text in [&notes_with_tab_nav, &switch_only, &insert_with_notes] {
        assert_eq!(strip_at(one(text), 119), None, "{text}");
        assert!(shown(one(text), 119), "{text}");
    }
    for text in [&switch_only, &notes_with_tab_nav] {
        assert_eq!(
            reason(footed(COLS, &[text]).rows()),
            Some(Reason::Layout),
            "{text}"
        );
    }
}

#[test]
fn pos_a_pane_wide_row_of_a_wrapped_footer_is_not_wide() {
    let plain = footer_text("Tab/Arrow keys", false, true);
    let mut hits = 0;
    for cols in 40..=110u16 {
        let rows = wrap_at(&plain, cols);
        if rows.len() < 2 || rows.len() > 3 || width(&rows[0]) != usize::from(cols) {
            continue;
        }
        hits += 1;
        let footer: Vec<&str> = rows.iter().map(String::as_str).collect();
        assert_eq!(
            reason_at(footed(cols, &footer).rows(), cols),
            None,
            "cols {cols}"
        );
    }
    assert!(hits > 0, "no pane width is filled by the first footer row");
}

#[test]
fn neg_a_one_row_footer_that_fills_the_pane_is_wide() {
    let one = footer_text(UPDOWN, false, true).replace(" \u{b7} Esc to cancel", "");
    let cols = u16::try_from(width(&one)).expect("width");
    let full = Ask {
        tabs: strings(&["Project"]),
        ..footed(cols, &[&one])
    };
    assert_eq!(reason_at(full.rows(), cols), Some(Reason::Wide));
}
