//! D1, second half: the wrap rules `F1` and `N-3`.

use super::support::{Claude, W, boxed, reason, run, text_of, widths, wrap};
use crate::draft::{DraftText, Unreadable, draft};
use crate::fixture::drawn::through_term;

#[test]
fn pos_a_row_that_a_two_cell_emoji_fills_joins_the_next_one_through_a_terminal() {
    // 34 cells and the two of the emoji are the 36 of the box.
    let rows = vec![format!("{}\u{2705}", run("x", 34)), "tail".to_owned()];
    let claude = Claude {
        cols: 40,
        ..boxed(&rows)
    };
    let shown = draft(&through_term(&claude.screen())).expect("a box");
    assert_eq!(shown.text, DraftText::Text(rows.concat()));
    assert!(shown.cursor_at_end);
}

fn narrow(lines: &[String]) -> Claude {
    Claude {
        cols: 100,
        ..boxed(lines)
    }
}

fn wide(n: usize) -> String {
    run("\u{65e5}", n)
}

#[test]
fn pos_the_space_claude_dropped_from_a_wrapped_row_still_counts_for_the_next_one() {
    let text = format!(
        "{} {} {} {} ww",
        run("x", 60),
        run("y", 55),
        run("z", 10),
        run("k", 102)
    );
    let lines = wrap(&text, W);
    assert_eq!(widths(&lines), [116, 113, 2]);
    assert_eq!(text_of(&boxed(&lines)), text);
    let alone = boxed(&[lines[1].clone(), "ww".to_owned()]);
    assert_eq!(text_of(&alone), format!("{}\nww", lines[1]));
}

#[test]
fn pos_a_chain_of_rows_that_are_full_only_with_their_dropped_space() {
    let text = format!(
        "{} {} {} {} ww {} qq",
        run("x", 60),
        run("y", 55),
        run("z", 10),
        run("k", 104),
        run("k", 112)
    );
    let lines = wrap(&text, W);
    assert_eq!(widths(&lines), [116, 115, 115, 2]);
    assert_eq!(text_of(&boxed(&lines)), text);
}

#[test]
fn pos_a_full_row_that_is_one_word_joins_the_next_with_nothing() {
    assert_eq!(
        text_of(&boxed(&[run("x", 116), run("x", 14)])),
        run("x", 130)
    );
    assert_eq!(widths(&wrap(&run("x", 130), W)), [116, 14]);
    assert_eq!(text_of(&boxed(&wrap(&run("x", 300), W))), run("x", 300));
}

#[test]
fn neg_a_full_row_with_a_space_then_a_word_reads_two_ways_and_is_a_layout() {
    let rows = [format!("{} {}", run("x", 55), run("y", 60)), run("z", 60)];
    assert_eq!(reason(&boxed(&rows)), Unreadable::Layout);
    let two = format!("{} {} {}", run("x", 55), run("y", 60), run("z", 60));
    let cut = format!("{} {}{}", run("x", 55), run("y", 60), run("z", 60));
    assert_eq!(wrap(&two, W), rows);
    assert_eq!(wrap(&cut, W), rows);
    assert_eq!(reason(&boxed(&wrap(&two, W))), Unreadable::Layout);
    let small = format!("{} {} {}", run("x", 35), run("y", 60), run("z", 40));
    assert_eq!(reason(&narrow(&wrap(&small, 96))), Unreadable::Layout);
    let fits = format!("{} {} {}", run("x", 55), run("y", 60), run("z", 56));
    assert_eq!(text_of(&boxed(&wrap(&fits, W))), fits);
}

#[test]
fn neg_a_short_word_and_a_125_character_word_are_unreadable() {
    let short = format!("{} {}", run("a", 10), run("b", 125));
    let lines = wrap(&short, W);
    assert_eq!(widths(&lines), [116, 20]);
    assert_eq!(reason(&boxed(&lines)), Unreadable::Layout);
    let other = format!("{} {} {}", run("a", 10), run("b", 105), run("b", 20));
    assert_eq!(wrap(&other, W), lines);
    let three = format!("{} {}", run("a", 30), run("b", 260));
    assert_eq!(reason(&boxed(&wrap(&three, W))), Unreadable::Layout);
    let small = format!("{} {}", run("a", 10), run("b", 105));
    assert_eq!(reason(&narrow(&wrap(&small, 96))), Unreadable::Layout);
}

#[test]
fn pos_a_soft_wrap_a_one_word_row_and_a_wide_junction_still_read() {
    let ab = vec!["ab"; 100].join(" ");
    assert_eq!(text_of(&boxed(&wrap(&ab, W))), ab);
    assert_eq!(text_of(&narrow(&wrap(&ab, 96))), ab);
    let joined = format!("ab {}", wide(70));
    assert_eq!(text_of(&boxed(&wrap(&joined, W))), joined);
    assert_eq!(text_of(&boxed(&wrap(&run("x", 130), W))), run("x", 130));
    let row = format!("{} {}", run("a", 100), run("b", 232));
    assert_eq!(text_of(&boxed(&wrap(&row, W))), row);
    let next = format!("{} {} {}", run("x", 5), run("y", 110), wide(4));
    let want = format!("{} {}{}", run("x", 5), run("y", 110), wide(4));
    assert_eq!(text_of(&boxed(&wrap(&next, W))), want);
}

#[test]
fn pos_a_long_word_moves_to_its_own_rows_joined_with_a_space() {
    let text = format!("{} {}", run("a", 100), run("b", 232));
    let lines = wrap(&text, W);
    assert_eq!(widths(&lines), [100, 116, 116]);
    assert_eq!(text_of(&boxed(&lines)), text);
}

#[test]
fn pos_the_model_at_100_columns() {
    let words = vec!["ab"; 100].join(" ");
    let lines = wrap(&words, 96);
    assert_eq!(lines[0].len(), 95);
    assert!(lines[1].starts_with('a'));
    assert_eq!(text_of(&narrow(&lines)), words);
}

#[test]
fn pos_a_wide_character_that_does_not_fit_leaves_a_row_short_and_still_joins() {
    let text = format!("ab {}", wide(70));
    let lines = wrap(&text, W);
    assert_eq!(widths(&lines), [115, 28]);
    assert_eq!(text_of(&boxed(&lines)), text);
    let soft = format!("{} {} {}", run("x", 50), run("y", 64), wide(2));
    let rows = wrap(&soft, W);
    assert_eq!(widths(&rows), [115, 4]);
    assert_eq!(text_of(&boxed(&rows)), soft);
    assert_eq!(text_of(&boxed(&wrap(&wide(80), W))), wide(80));
}

#[test]
fn neg_a_hard_line_of_exactly_116_cells_reads_as_a_soft_wrap() {
    let line = vec!["ab"; 39].join(" ");
    assert_eq!(line.len(), W);
    let want = format!("{line} cd");
    assert_eq!(text_of(&boxed(&[line.clone(), "cd".to_owned()])), want);
    let first = wrap(&want, W)[0].clone();
    assert_eq!(text_of(&boxed(&[first, "cd".to_owned()])), want);
}

#[test]
fn neg_a_full_row_of_one_word_a_space_and_a_word_lose_the_space() {
    let x = run("x", 116);
    let spaced = wrap(&format!("{x} foo"), W);
    assert_eq!(spaced, [x.clone(), "foo".to_owned()]);
    assert_eq!(text_of(&boxed(&spaced)), format!("{x}foo"));
    let at_100 = wrap(&format!("{} yy zz", run("x", 96)), 96);
    assert_eq!(text_of(&narrow(&at_100)), format!("{}yy zz", run("x", 96)));
    let long = format!("{x} {} c", run("b", 114));
    assert_eq!(widths(&wrap(&long, W)), [116, 114, 1]);
    let want = format!("{x}{}\nc", run("b", 114));
    assert_eq!(text_of(&boxed(&wrap(&long, W))), want);
    let double = wrap(&format!("{x}  foo"), W);
    assert_eq!(text_of(&boxed(&double)), format!("{x}foo"));
}

#[test]
fn neg_a_double_space_at_a_wrap_becomes_one_space() {
    let full = format!("{} {}", run("x", 60), run("y", 55));
    let after_full = wrap(&format!("{full}  foo"), W);
    assert_eq!(text_of(&boxed(&after_full)), format!("{full} foo"));
    let a = run("a", 114);
    let after_short = wrap(&format!("{a}  bb"), W);
    assert_eq!(text_of(&boxed(&after_short)), format!("{a} bb"));
}

#[test]
fn neg_a_word_that_does_not_fit_behind_a_full_row_leaves_an_empty_row() {
    let (x, y) = (run("x", 116), run("y", 116));
    let lines = wrap(&format!("{x} {y}"), W);
    assert_eq!(widths(&lines), [116, 0, 116]);
    assert_eq!(text_of(&boxed(&lines)), format!("{x}\n\n{y}"));
}

#[test]
fn neg_anything_else_breaks_with_a_newline() {
    let full = format!("{} {}", run("x", 60), run("y", 55));
    for second in ["  foo", " foo"] {
        let text = text_of(&boxed(&[full.as_str(), second]));
        assert_eq!(text, format!("{full}\n{second}"));
    }
    assert_eq!(text_of(&boxed(&["ab", "", "cd"])), "ab\n\ncd");
    let a = run("a", 50);
    assert_eq!(text_of(&boxed(&[a.as_str(), " b"])), format!("{a}\n b"));
    assert_eq!(text_of(&boxed(&[full.as_str(), ""])), format!("{full}\n"));
    let rows = [run("x", 116), run("x", 14)];
    let text = text_of(&narrow(&rows));
    assert_eq!(text, format!("{}\n{}", rows[0], rows[1]));
}
