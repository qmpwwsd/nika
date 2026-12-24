//! D1, first half: the box, its text and its rows.

use super::support::{
    Claude, PROMPT, W, boxed, fg, open, read, reason, rule, said, sentence, sig_of, styled,
    text_of, txt, wrap, wrap_model,
};
use crate::draft::{BoxMode, Draft, DraftText, InputBox, Unreadable, draft};
use crate::screen::Style;

#[test]
fn pos_one_line_gives_the_whole_shape_and_a_sig_of_state_mode_and_text() {
    let line = "fix the retry loop in acme-api";
    let shown = open(&boxed(&[line]));
    let want = Draft {
        text: DraftText::Text(line.to_owned()),
        mode: BoxMode::Prompt,
        sig: Some(sig_of("text", "prompt", line)),
        place: InputBox {
            top: 0,
            bottom: 2,
            tasks: None,
        },
        cursor_at_end: true,
        suggestion: None,
        queued: false,
        ghost: false,
    };
    assert_eq!(shown, want);
    let sig = shown.sig.expect("a sig");
    assert_eq!(sig.len(), 16);
    assert!(
        sig.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
}

#[test]
fn pos_the_width_comes_from_the_screen_or_from_the_rule_row_when_it_has_none() {
    let text = sentence(212);
    let mut screen = boxed(&wrap(&text, W)).screen();
    for cols in [120, 0] {
        screen.cols = cols;
        assert_eq!(said(&draft(&screen).expect("a box")), text, "cols {cols}");
    }
}

#[test]
fn pos_a_wrapped_212_character_draft_joins_its_rows_with_a_space() {
    let text = sentence(212);
    assert_eq!(text.len(), 212);
    let lines = wrap(&text, W);
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|line| line.len() <= W));
    let shown = open(&boxed(&lines));
    assert_eq!(shown.text, DraftText::Text(text));
    assert!(shown.cursor_at_end);
}

#[test]
fn pos_100_short_words_get_the_leading_space_of_a_full_row_back() {
    let text = vec!["ab"; 100].join(" ");
    let lines = wrap(&text, W);
    assert_eq!(super::support::widths(&lines), [116, 113, 68]);
    assert_eq!(
        super::support::widths(&wrap_model(&text, W)),
        [116, 114, 68]
    );
    assert!(lines[1].starts_with('a'));
    assert_eq!(text_of(&boxed(&lines)), text);
}

#[test]
fn pos_300_x_cut_at_116_join_without_a_space() {
    let x = |n| "x".repeat(n);
    assert_eq!(text_of(&boxed(&[x(116), x(116), x(68)])), x(300));
}

#[test]
fn pos_the_width_follows_the_pane_40_columns_wrap_at_36() {
    let text = sentence(100);
    let claude = Claude {
        cols: 40,
        ..boxed(&wrap(&text, 36))
    };
    assert_eq!(text_of(&claude), text);
}

#[test]
fn pos_a_space_at_the_end_of_a_row_is_not_text_and_not_doubled() {
    let a = format!("{} {} ", "a".repeat(19), "b".repeat(15));
    let claude = Claude {
        cols: 40,
        ..boxed(&[a.as_str(), "ccccc dd"])
    };
    let want = format!("{} {} ccccc dd", "a".repeat(19), "b".repeat(15));
    assert_eq!(text_of(&claude), want);
}

#[test]
fn pos_three_hard_lines_join_with_newlines() {
    let shown = open(&boxed(&["first line", "second line", "third line"]));
    assert_eq!(said(&shown), "first line\nsecond line\nthird line");
    assert!(shown.cursor_at_end);
}

#[test]
fn pos_a_blank_middle_line_is_an_empty_line() {
    assert_eq!(text_of(&boxed(&["first", "", "third"])), "first\n\nthird");
    let mut drawn = boxed(&["first", "x", "third"]).drawn();
    drawn.rows[2] = Vec::new();
    assert_eq!(
        said(&draft(&drawn.screen()).expect("a box")),
        "first\n\nthird"
    );
    assert_eq!(text_of(&boxed(&["first", ""])), "first\n");
    assert_eq!(text_of(&boxed(&["", "second"])), "\nsecond");
}

#[test]
fn pos_leading_and_double_spaces_are_kept_and_trailing_spaces_are_padding() {
    let spaced = "  indented  and  double";
    assert_eq!(text_of(&boxed(&[spaced])), spaced);
    let mut padding = boxed(&["abc   "]);
    padding.at.x = Some(5);
    let shown = open(&padding);
    assert_eq!(said(&shown), "abc");
    assert!(shown.cursor_at_end);
    assert_eq!(reason(&boxed(&["abc   "])), Unreadable::Trailing);
}

#[test]
fn pos_unicode_accents_a_check_mark_wide_characters_and_an_emoji() {
    let text = "h\u{e9}llo \u{2713} \u{65e5}\u{672c}\u{8a9e} \u{1f600}";
    let shown = open(&boxed(&[text]));
    assert_eq!(said(&shown), text);
    assert!(shown.cursor_at_end);
}

#[test]
fn pos_a_no_break_space_reads_as_a_space_and_only_it_follows_the_glyph() {
    let mut drawn = boxed(&["a\u{a0}b"]).drawn();
    assert_eq!(said(&draft(&drawn.screen()).expect("a box")), "a b");
    drawn.rows[1] = txt("\u{276f} a b");
    assert_eq!(draft(&drawn.screen()), None);
}

#[test]
fn pos_the_glyph_may_sit_after_up_to_two_spaces() {
    let mut drawn = boxed(&["x"]).drawn();
    drawn.rows[1] = txt(&format!("  {PROMPT}x"));
    drawn.cursor = (5, 1);
    let shown = draft(&drawn.screen()).expect("a box");
    assert_eq!(said(&shown), "x");
    assert!(shown.cursor_at_end);
}

#[test]
fn pos_an_indented_glyph_shifts_the_start_of_an_empty_box_too() {
    for (indent, col) in [("", 2), (" ", 3), ("  ", 4)] {
        for ghost in ["", "yes"] {
            let mut drawn = boxed(&[""]).drawn();
            drawn.rows[1] = styled(&[
                (&format!("{indent}{PROMPT}"), Style::default()),
                (ghost, super::support::dim()),
            ]);
            drawn.cursor = (col, 1);
            let shown = draft(&drawn.screen()).expect("a box");
            assert_eq!(shown.text, DraftText::Empty, "{indent:?} {ghost:?}");
            assert!(shown.cursor_at_end, "{indent:?} {ghost:?}");
        }
    }
}

#[test]
fn pos_a_hint_row_above_the_top_rule_is_outside_the_box() {
    let claude = Claude {
        hint: Some("Esc again to clear"),
        ..boxed(&["hello"])
    };
    let shown = open(&claude);
    assert_eq!(said(&shown), "hello");
    assert_eq!((shown.place.top, shown.place.bottom), (1, 3));
    assert!(shown.cursor_at_end);
}

#[test]
fn pos_a_draft_line_of_rule_dashes_is_a_line_of_the_draft() {
    let border = "\u{2500}".repeat(10);
    let shown = open(&boxed(&["a", border.as_str(), "! ls"]));
    assert_eq!(shown.mode, BoxMode::Prompt);
    assert_eq!(said(&shown), format!("a\n{border}\n! ls"));
    assert_eq!((shown.place.top, shown.place.bottom), (0, 4));
    for last in ["\u{276f} y", "plain"] {
        let text = text_of(&boxed(&["a", border.as_str(), last]));
        assert_eq!(text, format!("a\n{border}\n{last}"));
    }
    assert_eq!(
        text_of(&boxed(&["a", border.as_str()])),
        format!("a\n{border}")
    );
}

#[test]
fn neg_an_indented_rule_row_is_not_a_rule_row() {
    let mut drawn = boxed(&["hello"]).drawn();
    drawn.rows[0] = styled(&[(&format!("  {}", "\u{2500}".repeat(40)), fg(244))]);
    assert_eq!(draft(&drawn.screen()), None);
}

#[test]
fn pos_the_s9_wrap_sample_reads_back_as_the_original_text() {
    let words = vec!["ab"; 100];
    let lines = [
        words[..39].join(" "),
        words[39..77].join(" "),
        words[77..].join(" "),
    ];
    assert_eq!(super::support::widths(&lines), [116, 113, 68]);
    assert_eq!(wrap(&words.join(" "), W), lines);
    assert_eq!(text_of(&boxed(&lines)), words.join(" "));
}

#[test]
fn pos_a_short_row_and_a_word_join_with_a_space_only_when_the_word_did_not_fit() {
    let a = |n| "a".repeat(n);
    let narrow = |lines: &[String]| Claude {
        cols: 40,
        ..boxed(lines)
    };
    let pair = |first: usize, second: &str| boxed(&[a(first), second.to_owned()]);
    assert_eq!(text_of(&pair(114, "bb")), format!("{} bb", a(114)));
    assert_eq!(text_of(&pair(113, "bb")), format!("{}\nbb", a(113)));
    let at_34 = narrow(&[a(34), "bb".to_owned()]);
    assert_eq!(text_of(&at_34), format!("{} bb", a(34)));
    let at_33 = narrow(&[a(33), "bb".to_owned()]);
    assert_eq!(text_of(&at_33), format!("{}\nbb", a(33)));
    assert_eq!(text_of(&pair(110, "bbbbb")), format!("{}\nbbbbb", a(110)));
    assert_eq!(text_of(&pair(111, "bbbbb")), format!("{} bbbbb", a(111)));
    assert_eq!(text_of(&boxed(&["x", "y z"])), "x\ny z");
}

#[test]
fn pos_words_that_fill_a_row_exactly_join_the_next_word_with_a_space() {
    let text = format!("{} {} zz", "x".repeat(60), "y".repeat(55));
    let lines = wrap(&text, W);
    let full = format!("{} {}", "x".repeat(60), "y".repeat(55));
    assert_eq!(lines, [full.clone(), "zz".to_owned()]);
    assert_eq!(text_of(&boxed(&lines)), text);
    let small = format!("{} {} yy zz", "x".repeat(50), "y".repeat(45));
    assert_eq!(super::support::widths(&wrap(&small, 96)), [96, 5]);
    let claude = Claude {
        cols: 100,
        ..boxed(&wrap(&small, 96))
    };
    assert_eq!(text_of(&claude), small);
}

#[test]
fn pos_a_session_name_in_the_top_rule_and_vim_insert_change_nothing() {
    let claude = Claude {
        label: Some("acme-api"),
        insert: true,
        ..boxed(&["hello"])
    };
    assert_eq!(text_of(&claude), "hello");
    for label in ["History", "History 3/x"] {
        let claude = Claude {
            label: Some(label),
            ..boxed(&["hello"])
        };
        assert_eq!(text_of(&claude), "hello", "{label}");
    }
}

#[test]
fn pos_output_and_rule_rows_above_the_box_are_ignored() {
    let mut drawn = boxed(&["hello"]).drawn();
    let mut rows = vec![
        txt("build ok in web-shop"),
        rule(40),
        styled(&[("log line", Style::default())]),
    ];
    rows.append(&mut drawn.rows);
    drawn.rows = rows;
    drawn.cursor.1 += 3;
    let shown = draft(&drawn.screen()).expect("a box");
    assert_eq!(said(&shown), "hello");
    assert_eq!((shown.place.top, shown.place.bottom), (3, 5));
}

#[test]
fn neg_a_newline_that_looks_like_a_soft_wrap_reads_as_one() {
    let (a, b) = ("a".repeat(110), "b".repeat(8));
    assert_eq!(text_of(&boxed(&[a.clone(), b.clone()])), format!("{a} {b}"));
}

#[test]
fn pos_without_a_width_the_lower_rule_gives_it_in_a_narrow_pane() {
    let text = sentence(100);
    let mut screen = Claude {
        cols: 40,
        ..boxed(&wrap(&text, 36))
    }
    .screen();
    screen.cols = 0;
    assert_eq!(said(&draft(&screen).expect("a box")), text);
}

#[test]
fn neg_no_box_for_a_cursor_row_past_the_screen() {
    let mut drawn = boxed(&["hello"]).drawn();
    drawn.cursor.1 = u16::MAX;
    assert_eq!(draft(&drawn.screen()), None);
    assert!(read(&boxed(&["hello"])).is_some());
}
