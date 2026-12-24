//! Port map row G23 (R8B): "Switch model?" drawn in place of the input box, the footer last.

use super::fixtures::{
    COLS, read, read_at, row_at, step, step_at, switch_of, texts_rows, trailing, unread,
    with_agents,
};
use super::switch_fixture::{
    Below, EIGHTH, FOOT, LEAD, Question, Switch, TITLE, in_place, over_box, sentence,
};
use crate::dialog::{Focus, Reason};
use crate::fixture::row;
use crate::screen::Row;

fn parts() -> Switch {
    in_place(&Question::default(), EIGHTH)
}

#[test]
fn pos_the_24_row_shape_reads_with_the_title_and_two_options() {
    let rows = parts().rows();
    let got = step(rows.clone());
    let switch = switch_of(&got);
    assert_eq!(switch.title, TITLE);
    assert_eq!(switch.options.len(), 2);
    assert_eq!(
        switch.paragraphs,
        [LEAD.to_owned(), sentence("model-alpha")]
    );
    assert_eq!(got.focus, Some(Focus::Option(1)));
    assert!(!got.bypass);
    assert_eq!(got.top, row_at(&rows, TITLE) - 1);
    assert!(rows[got.top].text().chars().all(|c| c == '\u{2594}'));
}

#[test]
fn pos_both_focuses_read_with_one_sig() {
    let at = |focus| {
        step(
            in_place(
                &Question {
                    focus,
                    ..Question::default()
                },
                EIGHTH,
            )
            .rows(),
        )
    };
    let (one, two) = (at(1), at(2));
    assert_eq!(one.focus, Some(Focus::Option(1)));
    assert_eq!(two.focus, Some(Focus::Option(2)));
    assert_eq!(one.sig, two.sig);
}

#[test]
fn pos_a_u2500_rule_and_a_taller_pane_read_and_the_old_shape_takes_u2594() {
    let plain = in_place(&Question::default(), "\u{2500}").rows();
    switch_of(&step(plain.clone()));
    switch_of(&step(trailing(parts().rows(), 4)));
    let q = Question::default();
    let old = over_box(&parts(), q.cols, &Below::default());
    let got = step(old.clone());
    assert_eq!(switch_of(&got).options.len(), 2);
    assert_eq!(got.top, row_at(&old, TITLE) - 1);
}

#[test]
fn pos_the_live_width_and_narrower_read_with_one_sig() {
    let mut sigs = Vec::new();
    for cols in [111, 70, 45] {
        let q = Question {
            cols,
            ..Question::default()
        };
        let p = in_place(&q, EIGHTH);
        if cols == 111 {
            assert!(p.sentence.len() >= 2);
        }
        let got = step_at(p.rows(), cols);
        let switch = switch_of(&got);
        assert_eq!(
            switch.paragraphs,
            [LEAD.to_owned(), sentence("model-alpha")]
        );
        assert_eq!(switch.options.len(), 2);
        sigs.push(got.sig);
    }
    assert!(sigs.windows(2).all(|w| w[0] == w[1]));
}

#[test]
fn neg_a_pane_too_short_for_option_2_is_numbers() {
    let mut p = parts();
    p.opts.truncate(1);
    assert_eq!(read(p.rows()), unread(None, Reason::Numbers));
}

#[test]
fn neg_no_title_or_another_footer_is_no_dialog() {
    let mut no_title = parts();
    no_title.title.clear();
    let mut no_foot = parts();
    no_foot.footer.clear();
    let mut cases = vec![no_title, no_foot];
    for other in [
        "Enter to confirm \u{b7} Esc to go back".to_owned(),
        "Enter to select \u{b7} Esc to cancel".to_owned(),
        "Enter to confirm".to_owned(),
        "Esc to cancel".to_owned(),
        format!("{FOOT} now"),
        format!("x {FOOT}"),
    ] {
        let mut p = parts();
        p.footer = texts_rows(&[&format!("  {other}")]);
        cases.push(p);
    }
    for (n, p) in cases.into_iter().enumerate() {
        assert_eq!(read(p.rows()), None, "case {n}");
    }
}

#[test]
fn neg_the_title_twice_is_layout() {
    let mut quoted = parts();
    quoted.above = texts_rows(&["\u{23fa} I saw this:", &format!("  {TITLE}"), ""]);
    let mut far = parts();
    let mut above = vec![row(&format!("  {TITLE}"))];
    above.extend(texts_rows(&vec!["\u{23fa} filler"; 20]));
    above.push(row(""));
    far.above = above;
    let mut inside = parts();
    inside.lead = texts_rows(&[&format!("  {TITLE}")]);
    for p in [quoted, far, inside] {
        assert_eq!(read(p.rows()), unread(None, Reason::Layout));
    }
}

#[test]
fn neg_any_row_under_the_footer_makes_it_no_dialog() {
    let rule = "\u{2500}".repeat(usize::from(COLS));
    let under: [&[&str]; 5] = [
        &["  some text under it"],
        &["  \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)"],
        &[&rule],
        &[&rule, "\u{276f}", &rule],
        &["", "", "  later text"],
    ];
    for (n, under) in under.iter().enumerate() {
        let mut rows = parts().rows();
        rows.extend(texts_rows(under));
        assert_eq!(read(rows), None, "case {n}");
    }
    assert_eq!(read(with_agents(parts().rows(), 2)), None);
}

#[test]
fn neg_the_title_more_than_24_rows_above_the_footer_is_not_recognised() {
    let lead = |n: usize| {
        let mut p = parts();
        p.lead = texts_rows(&vec!["  filler row"; n]);
        p.rows()
    };
    assert_eq!(switch_of(&step(lead(20))).title, TITLE);
    assert_eq!(read(lead(21)), None);
}

#[test]
fn neg_a_rule_that_is_neither_all_one_glyph_nor_the_other_is_layout() {
    let cols = usize::from(COLS);
    let cases: [(&str, Vec<Row>); 7] = [
        (
            "mixed",
            texts_rows(&[&format!(
                "{}{}",
                EIGHTH.repeat(10),
                "\u{2500}".repeat(cols - 10)
            )]),
        ),
        ("one eighth glyph", texts_rows(&[EIGHTH])),
        ("one line glyph", texts_rows(&["\u{2500}"])),
        ("another block", texts_rows(&[&"\u{2581}".repeat(cols)])),
        ("dashed", texts_rows(&[&"\u{254c}".repeat(cols)])),
        (
            "labelled",
            texts_rows(&[&format!(
                "\u{2500}\u{2500} name {}",
                "\u{2500}".repeat(cols - 8)
            )]),
        ),
        ("none", Vec::new()),
    ];
    for (name, top) in cases {
        let mut p = parts();
        p.top = top;
        assert_eq!(read(p.rows()), unread(None, Reason::Layout), "{name}");
    }
}

#[test]
fn pos_a_bypass_mention_sets_bypass_and_the_nudge_title_is_neither() {
    let q = Question {
        model: "bypass-model",
        ..Question::default()
    };
    assert!(step(in_place(&q, EIGHTH).rows()).bypass);
    let mut nudge = parts();
    nudge.title = texts_rows(&["  Teach auto mode about your environment?"]);
    assert_eq!(read_at(nudge.rows(), COLS), None);
}
