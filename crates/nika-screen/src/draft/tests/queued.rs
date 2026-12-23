//! D3: Claude's placeholder while messages are queued.

use super::support::{
    Claude, Drawn, PROMPT, Spans, boxed, boxed_spans, dim, empty_box, faint, fg, ghost_box, open,
    read, said, styled,
};
use crate::draft::{Draft, DraftText, Unreadable, draft, squashed};
use crate::screen::Style;

const PLACEHOLDER: &str = "Press up to edit queued messages";
const BUSY: &str = "\u{23f5}\u{23f5} auto mode on (shift+tab to cycle) \u{b7} esc to interrupt";

fn queued_box() -> Draft {
    empty_box(None, true, true)
}

fn busy(claude: Claude) -> Claude {
    Claude {
        footer: Some(BUSY),
        ..claude
    }
}

/// The screen with rows above the box; the cursor moves down with it.
fn above(claude: &Claude, rows: &[Spans]) -> Drawn {
    let mut drawn = claude.drawn();
    let mut all = rows.to_vec();
    all.append(&mut drawn.rows);
    drawn.rows = all;
    drawn.cursor.1 += u16::try_from(rows.len()).unwrap_or(u16::MAX);
    drawn
}

fn shifted(mut draft: Draft, by: usize) -> Draft {
    draft.place.top += by;
    draft.place.bottom += by;
    draft
}

fn queued_rows() -> Vec<Spans> {
    vec![
        styled(&[(
            "\u{276f} Queued note: when you see this, reply with the word blue.",
            fg(246),
        )]),
        styled(&[("  ctrl+x ctrl+s to send now", fg(246))]),
    ]
}

fn spinner() -> Vec<Spans> {
    vec![styled(&[(
        "\u{2736} Working\u{2026} (12s \u{b7} esc to interrupt)",
        fg(174),
    )])]
}

#[test]
fn pos_the_dim_placeholder_in_an_empty_box_is_queued_and_no_suggestion() {
    for cols in [120, 171] {
        for (insert, footer) in [
            (false, None),
            (true, None),
            (false, Some(BUSY)),
            (true, Some(BUSY)),
        ] {
            let claude = Claude {
                cols,
                insert,
                footer,
                ..ghost_box(PLACEHOLDER)
            };
            assert_eq!(open(&claude), queued_box(), "{cols} {insert} {footer:?}");
        }
    }
}

#[test]
fn pos_the_live_shape_with_a_coloured_glyph_and_no_break_spaces() {
    let mut drawn = ghost_box(PLACEHOLDER).drawn();
    drawn.rows[1][0] = (PROMPT.to_owned(), fg(246));
    assert_eq!(draft(&drawn.screen()), Some(queued_box()));
    let joined = ghost_box(&PLACEHOLDER.replace(' ', "\u{a0}"));
    assert_eq!(open(&joined), queued_box());
    let padded = ghost_box(&format!("  {PLACEHOLDER}  "));
    assert_eq!(open(&padded), queued_box());
}

#[test]
fn pos_a_queued_box_keeps_the_sig_of_every_empty_box() {
    let queued = ghost_box(PLACEHOLDER);
    assert_eq!(open(&queued).sig, open(&boxed(&[""])).sig);
    assert!(open(&queued).queued);
    let shown = squashed(&queued.screen()).expect("a box with rows");
    assert_eq!((shown.text.as_str(), shown.ghost), ("", true));
}

#[test]
fn pos_queued_text_its_hint_and_the_spinner_above_the_box_change_nothing() {
    let plain = busy(ghost_box(PLACEHOLDER));
    let base = draft(&plain.screen()).expect("a box");
    assert_eq!(base, queued_box());
    let rows = queued_rows();
    let mut stacks = vec![rows.clone(), [rows.clone(), spinner()].concat()];
    stacks.push([spinner(), vec![Vec::new()], rows.clone()].concat());
    let more = vec![
        styled(&[("\u{276f} Another queued note", fg(246))]),
        rows[1].clone(),
    ];
    stacks.push([rows.clone(), more, spinner()].concat());
    for stack in stacks {
        let shown = draft(&above(&plain, &stack).screen());
        assert_eq!(
            shown,
            Some(shifted(base.clone(), stack.len())),
            "{}",
            stack.len()
        );
    }
    let three = [queued_rows(), spinner()].concat();
    let text = busy(boxed(&["fix the retry loop"]));
    let shown = draft(&above(&text, &three).screen()).expect("a box");
    assert!(!shown.queued);
    let unstacked = draft(&text.screen()).expect("a box");
    assert_eq!(shown, shifted(unstacked, 3));
    let none = busy(boxed(&[""]));
    let shown = draft(&above(&none, &three).screen());
    assert_eq!(shown, Some(shifted(empty_box(None, false, false), 3)));
}

#[test]
fn pos_a_paste_hint_row_above_the_top_rule_leaves_the_box_read_intact() {
    for line in ["", "fix the retry loop"] {
        let ghost = line.is_empty().then(|| PLACEHOLDER.to_owned());
        let without = Claude {
            ghost: ghost.clone(),
            ..boxed(&[line])
        };
        let with = Claude {
            hint: Some("Ctrl+Y to paste deleted text"),
            ..without.clone()
        };
        let shown = open(&with);
        assert_eq!(shown, shifted(open(&without), 1));
        assert_eq!(shown.queued, ghost.is_some());
    }
}

#[test]
fn pos_a_normal_dim_suggestion_still_reads_and_is_not_queued() {
    let tests = ghost_box("run the tests in acme-api");
    assert_eq!(
        open(&tests),
        empty_box(Some("run the tests in acme-api"), false, true)
    );
    let yes = busy(Claude {
        insert: true,
        ..ghost_box("yes")
    });
    assert_eq!(open(&yes), empty_box(Some("yes"), false, true));
    let wrapped = open(&boxed_spans(vec![
        faint("add a test for the retry loop and"),
        faint("check the backoff"),
    ]));
    assert_eq!(
        wrapped.suggestion.as_deref(),
        Some("add a test for the retry loop and check the backoff")
    );
    assert!(!wrapped.queued);
}

#[test]
fn pos_the_placeholder_wrapped_over_two_ghost_rows_is_still_the_placeholder() {
    let claude = Claude {
        cols: 40,
        ..boxed_spans(vec![faint("Press up to edit"), faint("queued messages")])
    };
    let shown = open(&claude);
    assert_eq!(shown.text, DraftText::Empty);
    assert!(shown.queued);
    assert_eq!(shown.suggestion, None);
}

#[test]
fn neg_the_same_words_as_normal_text_are_a_draft() {
    let shown = open(&boxed(&[PLACEHOLDER]));
    assert_eq!(said(&shown), PLACEHOLDER);
    assert!(!shown.queued && !shown.ghost);
    assert_eq!(shown.suggestion, None);
}

#[test]
fn neg_the_placeholder_as_a_completion_after_typed_text_is_not_queued() {
    let claude = Claude {
        ghost: Some(format!(" {PLACEHOLDER}")),
        ..boxed(&["hello"])
    };
    let shown = open(&claude);
    assert_eq!(said(&shown), "hello");
    assert!(!shown.queued);
    assert_eq!(shown.suggestion, None);
}

#[test]
fn neg_a_try_example_and_other_dim_text_are_not_queued() {
    let tried = open(&ghost_box("Try \"fix typecheck errors\""));
    assert_eq!(tried, empty_box(None, false, true));
    for text in [
        "Message acme-api",
        "Press Enter to send",
        "ctrl+x ctrl+s to send now",
    ] {
        let shown = open(&ghost_box(text));
        assert!(!shown.queued, "{text}");
        assert_eq!(shown.suggestion.as_deref(), Some(text));
    }
}

#[test]
fn neg_more_or_less_than_the_placeholder_words_is_a_suggestion() {
    for text in [
        "Press up to edit queued messages now",
        "now Press up to edit queued messages",
        "Press up to edit queued messages.",
        "Press up to edit",
        "queued messages",
        "Press up to edit queued",
        "Press up to edit queued message",
        "press up to edit queued messages",
        "Press up to edit queued  messages please",
    ] {
        let shown = open(&ghost_box(text));
        assert!(!shown.queued, "{text}");
        let words: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(shown.suggestion, Some(words.join(" ")), "{text}");
    }
    let two = open(&boxed_spans(vec![faint(PLACEHOLDER), faint("and more")]));
    assert!(!two.queued);
    assert_eq!(two.suggestion, Some(format!("{PLACEHOLDER} and more")));
}

#[test]
fn neg_an_unreadable_box_is_never_queued() {
    let history = Claude {
        label: Some("History 3/3"),
        ..boxed(&["an old prompt"])
    };
    assert!(!open(&history).queued);
    let mixed = boxed_spans(vec![styled(&[
        (PLACEHOLDER, dim()),
        ("typed", Style::default()),
    ])]);
    let shown = read(&mixed).expect("a box");
    assert_eq!(shown.text, DraftText::Unreadable(Unreadable::Layout));
    assert!(!shown.queued);
}
