//! Port map row G20 (`the bar in front of the review step's question rows`, FX2 and LC19 F2).

use super::fixtures::{read_at, review_of, row_at};
use super::review_bar_fixture::{
    C, Item, Q1, Q2, Q3, bar, both, item, items, moved, pairs, read_c, reason_c, review, review_at,
    sentence, swap,
};
use crate::dialog::Reason;
use crate::fixture::row;
use crate::screen::Row;

#[test]
fn pos_barred_question_rows_read_as_the_pairs_the_text_says() {
    let rows = review(&items([true, true]));
    row_at(&rows, " \u{2502} \u{25cf} Which colour");
    row_at(&rows, " \u{2502}   given that the guide");
    let read = read_c(rows);
    assert_eq!(
        pairs(&read),
        [both(&Q1.join(" "), "amber"), both(Q2, "two")]
    );
    assert!(review_of(&read).tabs.iter().all(|t| t.answered));
    assert_eq!(read.focus, Some(crate::dialog::Focus::Option(1)));
}

#[test]
fn pos_the_bar_changes_neither_the_step_nor_its_sig() {
    let barred = read_c(review(&items([true, true])));
    assert_eq!(barred, read_c(review(&items([false, false]))));
    let green = [item(&Q1, true, &["green"]), item(&[Q2], true, &["two"])];
    assert_ne!(barred.sig, read_c(review(&green)).sig);
}

#[test]
fn pos_three_barred_rows_and_a_wrapped_answer_join_with_one_space() {
    let shown = [
        item(&Q3, true, &["the signal book", "on the quay"]),
        item(&[Q2], true, &["two"]),
    ];
    let read = read_c(review(&shown));
    assert_eq!(
        pairs(&read)[0],
        both(&Q3.join(" "), "the signal book on the quay")
    );
}

#[test]
fn pos_the_warning_and_a_barred_pair_read_together() {
    let shown = [item(&Q1, true, &["amber"])];
    let read = read_c(review_at(C, &shown, &["Project", "Tools"], &[0], true));
    assert!(review_of(&read).warn);
    assert_eq!(review_of(&read).pairs.len(), 1);
}

#[test]
fn pos_a_barred_and_an_unbarred_question_read_in_either_order() {
    let short = |barred| item(&[Q2], barred, &["two"]);
    let long = |barred| item(&Q1, barred, &["amber"]);
    for [first, second] in [[short(false), long(true)], [long(true), short(false)]] {
        let shown = [first, second];
        let read = read_c(review(&shown));
        let plain = shown.map(|i| Item { barred: false, ..i });
        assert_eq!(read.sig, read_c(review(&plain)).sig);
        let all = plain.map(|i| Item { barred: true, ..i });
        assert_eq!(read.sig, read_c(review(&all)).sig);
    }
    let three = [
        item(&Q3, true, &["x"]),
        item(&[Q2], false, &["two"]),
        item(&Q1, true, &["amber"]),
    ];
    let read = read_c(review_at(C, &three, &["A", "B", "C"], &[0, 1, 2], false));
    let answers: Vec<String> = pairs(&read).into_iter().map(|p| p.1).collect();
    assert_eq!(answers, ["x", "two", "amber"]);
}

#[test]
fn neg_a_mix_of_barred_and_unbarred_rows_inside_one_question_is_layout() {
    let rows = review(&items([true, true]));
    let rest = row_at(&rows, "given that the guide");
    let unbarred_rest = swap(&rows, rest, moved(&rows, rest, "   ", 5));
    let unbarred_first = swap(&rows, rest - 1, moved(&rows, rest - 1, " \u{25cf} ", 5));
    let three = review(&[item(&Q3, true, &["x"]), item(&[Q2], true, &["two"])]);
    let mid = row_at(&three, "given that the crew rota");
    let middle = swap(&three, mid, moved(&three, mid, "   ", 5));
    for rows in [unbarred_rest, unbarred_first, middle] {
        assert_eq!(reason_c(rows), Some(Reason::Layout));
    }
}

#[test]
fn neg_a_mixed_review_still_refuses_a_mix_inside_one_question() {
    let mixed = review(&[item(&[Q2], false, &["two"]), item(&Q1, true, &["amber"])]);
    read_c(mixed.clone());
    let rest = row_at(&mixed, "given that the guide");
    let unbarred_rest = swap(&mixed, rest, moved(&mixed, rest, "   ", 5));
    let unbarred_first = swap(&mixed, rest - 1, moved(&mixed, rest - 1, " \u{25cf} ", 5));
    let short = row_at(&mixed, "How many keepers");
    let text: String = mixed[short].text().chars().skip(3).collect();
    read_c(swap(&mixed, short, bar(&format!("\u{25cf} {text}"))));
    let wrapped = review(&[item(&Q3, false, &["x"]), item(&Q1, true, &["amber"])]);
    let wrest = row_at(&wrapped, "given that the crew rota");
    let text: String = wrapped[wrest].text().chars().skip(3).collect();
    let one_barred = swap(&wrapped, wrest, bar(&format!("  {text}")));
    for rows in [unbarred_rest, unbarred_first, one_barred] {
        assert_eq!(reason_c(rows), Some(Reason::Layout));
    }
}

#[test]
fn neg_a_bar_in_front_of_an_answer_row_or_with_no_text_is_layout() {
    let rows = review(&items([true, true]));
    let at = row_at(&rows, "\u{2192} amber");
    let wrapped = review(&[
        item(&Q1, true, &["the signal book", "on the quay"]),
        item(&[Q2], true, &["two"]),
    ]);
    read_c(wrapped.clone());
    let rest = row_at(&wrapped, "on the quay");
    for rows in [
        swap(&rows, at, bar("  \u{2192} amber")),
        swap(&rows, at, bar("\u{2192} amber")),
        swap(&wrapped, rest, bar("  on the quay")),
        swap(&rows, at + 1, row(" \u{2502}")),
    ] {
        assert_eq!(reason_c(rows), Some(Reason::Layout));
    }
}

#[test]
fn neg_a_bar_in_front_of_the_options_or_the_question_line_is_not_read() {
    let barred_at = |rows: &[Row], part: &str| {
        let at = row_at(rows, part);
        let text = rows[at].text();
        swap(rows, at, row(&format!(" \u{2502} {text}")))
    };
    let rows = review(&items([true, true]));
    for part in ["1. Submit answers", "Ready to submit"] {
        assert_eq!(
            reason_c(barred_at(&rows, part)),
            Some(Reason::Layout),
            "{part}"
        );
    }
    assert_eq!(read_at(barred_at(&rows, "2. Cancel"), C), None);
    let plain = review(&items([false, false]));
    assert_eq!(
        reason_c(barred_at(&plain, "1. Submit answers")),
        Some(Reason::Layout)
    );
}

#[test]
fn neg_a_barred_row_as_wide_as_the_pane_with_no_rest_is_wide() {
    let shown = [item(&["Which colour?"], true, &["amber"])];
    let rows = review_at(C, &shown, &["Project", "Tools"], &[0], true);
    let at = row_at(&rows, "Which colour?");
    let wide = swap(
        &rows,
        at,
        bar(&format!("\u{25cf} {}", "a".repeat(usize::from(C) - 5))),
    );
    assert_eq!(reason_c(wide), Some(Reason::Wide));
    let fits = swap(
        &rows,
        at,
        bar(&format!("\u{25cf} {}", "a".repeat(usize::from(C) - 6))),
    );
    read_c(fits);
}

/// The text after ` \u{2502} \u{25cf} ` that makes a barred row exactly `C` columns.
const BARRED: usize = 95;
/// The text after ` \u{25cf} ` that makes an unbarred row exactly `C` columns.
const PLAIN: usize = 97;
const REST: &str = "so that the keepers can agree beforehand?";

fn full_rows(rows: &[Row]) -> usize {
    rows.iter()
        .map(Row::text)
        .filter(|t| t.chars().count() == usize::from(C) && !t.chars().all(|c| c == '\u{2500}'))
        .count()
}

/// Two pairs: the first question's rows, then `Q2`.
fn exempt_review(q: &[&str], barred: bool, a: &[&str]) -> Vec<Row> {
    review(&[item(q, barred, a), item(&[Q2], barred, &["two"])])
}

#[test]
fn pos_a_full_barred_row_with_its_wrapped_rest_reads() {
    let a = sentence(BARRED, 0);
    let rows = exempt_review(&[&a, REST], true, &["amber"]);
    assert_eq!(full_rows(&rows), 1);
    let read = read_c(rows);
    assert_eq!(pairs(&read)[0], both(&format!("{a} {REST}"), "amber"));
    let at = a.rfind(' ').unwrap_or_default();
    let narrow = [&a[..at], &format!("{} {REST}", &a[at + 1..])];
    let narrow = exempt_review(&narrow, true, &["amber"]);
    assert_eq!(full_rows(&narrow), 0);
    assert_eq!(read_c(narrow), read);
}

#[test]
fn pos_full_unbarred_and_barred_questions_read_side_by_side() {
    let a = sentence(PLAIN, 3);
    let plain = [
        item(&[&a, REST], false, &["amber"]),
        item(&[Q2], false, &["two"]),
    ];
    let rows = review(&plain);
    assert_eq!(full_rows(&rows), 1);
    assert_eq!(pairs(&read_c(rows))[0].0, format!("{a} {REST}"));
    let second = sentence(BARRED, 6);
    let mixed = [
        item(&[&a, REST], false, &["amber"]),
        item(&[&second, "is the second rest?"], true, &["two"]),
    ];
    let rows = review(&mixed);
    assert_eq!(full_rows(&rows), 2);
    let read = read_c(rows);
    assert_eq!(pairs(&read)[1].0, format!("{second} is the second rest?"));
    let unbarred = mixed.map(|i| Item { barred: false, ..i });
    assert_eq!(read.sig, read_c(review(&unbarred)).sig);
}

#[test]
fn pos_three_full_rows_in_two_questions_read() {
    let long = [
        sentence(BARRED, 0),
        sentence(BARRED, 4),
        "and who confirms it?".to_owned(),
    ];
    let short = [
        sentence(BARRED, 7),
        "is the rest of the second one?".to_owned(),
    ];
    let rows = review(&[
        item(&[&long[0], &long[1], &long[2]], true, &["amber"]),
        item(&[&short[0], &short[1]], true, &["two", "on the quay"]),
    ]);
    assert_eq!(full_rows(&rows), 3);
    assert_eq!(
        pairs(&read_c(rows)),
        [
            both(&long.join(" "), "amber"),
            both(&short.join(" "), "two on the quay")
        ]
    );
}

#[test]
fn neg_a_full_row_with_no_rest_row_is_wide() {
    for flags in [[true, true], [false, false], [true, false], [false, true]] {
        let fit = |n: usize, delta: usize| {
            let base = if flags[n] { BARRED } else { PLAIN };
            sentence(base - delta, n * 2)
        };
        let build = |delta| {
            let (first, second) = (fit(0, 0), fit(1, delta));
            review(&[
                item(&[&first, REST], flags[0], &["amber"]),
                item(&[&second], flags[1], &["two"]),
            ])
        };
        assert_eq!(full_rows(&build(0)), 2, "{flags:?}");
        assert_eq!(reason_c(build(0)), Some(Reason::Wide), "{flags:?}");
        read_c(build(1));
    }
    let a = sentence(BARRED, 0);
    let single = exempt_review(&[&a], true, &["amber"]);
    assert_eq!(reason_c(single), Some(Reason::Wide));
}

#[test]
fn neg_the_last_row_of_a_question_is_not_exempt() {
    let (first, second) = (sentence(BARRED, 0), sentence(BARRED, 5));
    let rows = exempt_review(&[&first, &second], true, &["amber"]);
    assert_eq!(full_rows(&rows), 2);
    assert_eq!(reason_c(rows), Some(Reason::Wide));
    let fits = sentence(BARRED - 1, 5);
    read_c(exempt_review(&[&first, &fits], true, &["amber"]));
    let unbarred = [sentence(PLAIN, 0), sentence(PLAIN, 5)];
    let plain = exempt_review(&[&unbarred[0], &unbarred[1]], false, &["amber"]);
    assert_eq!(reason_c(plain), Some(Reason::Wide));
    let long = sentence(BARRED, 8);
    let three = exempt_review(&["Which flag goes up first?", &long], true, &["amber"]);
    assert_eq!(reason_c(three), Some(Reason::Wide));
}

#[test]
fn neg_full_answer_heading_and_question_line_rows_are_wide() {
    let a = sentence(BARRED, 0);
    let q = [a.as_str(), REST];
    read_c(exempt_review(&q, true, &["amber"]));
    let full = sentence(BARRED, 1);
    assert_eq!(
        reason_c(exempt_review(&q, true, &[&full])),
        Some(Reason::Wide)
    );
    let fits = sentence(BARRED - 1, 1);
    read_c(exempt_review(&q, true, &[&fits]));
    let wrapped = format!("{full} on the quay");
    let read = read_c(exempt_review(&q, true, &[&full, "on the quay"]));
    assert_eq!(pairs(&read)[0].1, wrapped);
    let second = review(&[
        item(&q, true, &["amber"]),
        item(&[Q2], true, &[&full, "on the quay"]),
    ]);
    assert_eq!(pairs(&read_c(second))[1].1, wrapped);
    let rows = exempt_review(&q, true, &["amber"]);
    for text in ["Ready to submit your answers?", "Review your answers"] {
        let at = row_at(&rows, text);
        let pad = format!("{}{text}", " ".repeat(usize::from(C) - text.len()));
        assert_eq!(reason_c(swap(&rows, at, row(&pad))), Some(Reason::Wide));
    }
    let text = "Ready to submit your answers?";
    let pad = format!("{}{text}", " ".repeat(usize::from(C) - 30));
    read_c(swap(&rows, row_at(&rows, text), row(&pad)));
}

#[test]
fn neg_a_rest_row_of_the_other_bar_state_does_not_exempt() {
    let a = sentence(BARRED, 0);
    let barred = exempt_review(&[&a, REST], true, &["amber"]);
    read_c(barred.clone());
    let at = row_at(&barred, REST);
    let unbarred = swap(&barred, at, moved(&barred, at, "   ", 5));
    assert_eq!(reason_c(unbarred), Some(Reason::Wide));
    let c = sentence(PLAIN, 0);
    let plain = exempt_review(&[&c, REST], false, &["amber"]);
    read_c(plain.clone());
    let at = row_at(&plain, REST);
    let text: String = plain[at].text().chars().skip(3).collect();
    let rebarred = swap(&plain, at, bar(&format!("  {text}")));
    assert_eq!(reason_c(rebarred), Some(Reason::Wide));
    let b = sentence(BARRED, 5);
    let three = exempt_review(&[&a, &b, REST], true, &["amber"]);
    read_c(three.clone());
    let at = row_at(&three, REST);
    let second = swap(&three, at, moved(&three, at, "   ", 5));
    assert_eq!(reason_c(second), Some(Reason::Wide));
    let second_row = row_at(&three, &b);
    let first = swap(&three, second_row, moved(&three, second_row, "   ", 5));
    assert_eq!(reason_c(first), Some(Reason::Wide));
}

#[test]
fn neg_a_blank_row_between_a_full_row_and_its_rest_is_wide() {
    let a = sentence(BARRED, 0);
    let rows = exempt_review(&[&a, REST], true, &["amber"]);
    let at = row_at(&rows, &a);
    let mut gap = rows;
    gap.insert(at + 1, row(""));
    assert_eq!(reason_c(gap), Some(Reason::Wide));
}
