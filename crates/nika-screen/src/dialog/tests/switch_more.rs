//! Port map row G23 (R8), what "Switch model?" refuses.

use super::fixtures::{COLS, read, read_at, step, switch_of, texts_rows, trailing, unread};
use super::switch_fixture::{Below, Question, Switch, TITLE, over_box};
use crate::dialog::{Focus, Reason};
use crate::fixture::row;
use crate::screen::Row;

fn parts() -> Switch {
    Question::default().parts()
}

fn over(parts: &Switch) -> Vec<Row> {
    over_box(parts, COLS, &Below::default())
}

fn edited(edit: impl FnOnce(&mut Switch)) -> Vec<Row> {
    let mut p = parts();
    edit(&mut p);
    over(&p)
}

fn refused(reason: Reason) -> Option<crate::dialog::Dialog> {
    unread(None, reason)
}

#[test]
fn neg_a_missing_a_third_or_misnumbered_option_is_numbers() {
    let one = edited(|p| p.opts.truncate(1));
    let three = edited(|p| p.opts.push(row("    3. Don't ask again")));
    let gap = edited(|p| {
        p.opts = texts_rows(&[
            "  \u{276f} 2. Yes, switch to model-alpha",
            "    3. No, go back",
        ]);
    });
    let swapped = edited(|p| p.opts.reverse());
    let none = edited(|p| p.opts.clear());
    for (n, rows) in [one, three, gap, swapped, none].into_iter().enumerate() {
        assert_eq!(read(rows), refused(Reason::Numbers), "case {n}");
    }
}

#[test]
fn neg_the_title_twice_is_layout() {
    let filler = vec!["\u{23fa} filler"; 20];
    let mut far = vec![format!("  {TITLE}")];
    far.extend(filler.iter().map(|s| (*s).to_owned()));
    far.push(String::new());
    let quoted = vec![
        "\u{23fa} I saw this:".to_owned(),
        format!("  {TITLE}"),
        String::new(),
    ];
    for above in [quoted, far] {
        let rows = edited(|p| p.above = above.iter().map(|t| row(t)).collect());
        assert_eq!(read(rows), refused(Reason::Layout));
    }
    let inside = edited(|p| p.lead = texts_rows(&[&format!("  {TITLE}")]));
    assert_eq!(read(inside), refused(Reason::Layout));
    let status = Below {
        status: vec![TITLE.to_owned()],
        ..Below::default()
    };
    assert_eq!(
        read(over_box(&parts(), COLS, &status)),
        refused(Reason::Layout)
    );
}

#[test]
fn neg_the_whole_dialog_quoted_above_an_idle_box_is_on_screen_and_not_read() {
    let mut p = parts();
    p.top.clear();
    p.above.clear();
    let mut rows = texts_rows(&["\u{23fa} The dialog reads:", ""]);
    rows.extend(p.rows());
    let idle = Below::default();
    let rule = "\u{2500}".repeat(usize::from(COLS));
    rows.extend(texts_rows(&[&rule, "\u{276f}", &rule, idle.mode]));
    assert_eq!(read(rows), refused(Reason::Layout));
}

#[test]
fn neg_clean_removes_bidi_controls_and_zero_width_from_paragraphs_and_labels() {
    let rows = edited(|p| {
        p.lead = texts_rows(&[
            "  Your next response will be slow\u{202e}er and\u{85}use more\u{200b}tokens",
        ]);
        p.sentence = texts_rows(&[
            "  Switching to model-alpha means the hist\u{202e}ory is re\u{200b}-read\u{85}again.",
        ]);
        p.opts = texts_rows(&[
            "  \u{276f} 1. Yes, switch to mod\u{202e}el\u{200b}-alpha",
            "    2. No, go\u{85}back",
        ]);
    });
    let got = step(rows);
    let switch = switch_of(&got);
    assert_eq!(
        switch.paragraphs,
        [
            "Your next response will be slow er and use more tokens".to_owned(),
            "Switching to model-alpha means the hist ory is re -read again.".to_owned(),
        ]
    );
    let labels: Vec<&str> = switch.options.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(labels, ["Yes, switch to mod el -alpha", "No, go back"]);
}

#[test]
fn pos_bypass_from_the_mode_line_an_option_a_sentence_or_the_rows_above() {
    let mode = Below {
        mode: "  \u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle)",
        ..Below::default()
    };
    let got = step(over_box(&parts(), COLS, &mode));
    assert!(got.bypass);
    assert_eq!(switch_of(&got).title, TITLE);
    let q = Question {
        model: "bypass-model",
        ..Question::default()
    };
    assert!(step(over(&q.parts())).bypass);
    let lead =
        edited(|p| p.lead = texts_rows(&["  Your next response will bypass the usual checks"]));
    assert!(step(lead).bypass);
    let above = edited(|p| p.above = texts_rows(&["\u{23fa} Mode: bypass permissions on", ""]));
    assert!(step(above).bypass);
    assert!(!step(over(&parts())).bypass);
}

#[test]
fn neg_a_wide_or_clipped_row_and_a_narrow_pane() {
    let long = format!(
        "  \u{276f} 1. Yes, switch to {}",
        "m".repeat(usize::from(COLS))
    );
    let long: String = long.chars().take(usize::from(COLS)).collect();
    let wide = edited(|p| p.opts[0] = row(&long));
    assert_eq!(read(wide), refused(Reason::Wide));
    let clipped = edited(|p| p.opts[0] = row("  \u{276f} 1. Yes, switch to model-al\u{2026}"));
    assert_eq!(read(clipped), refused(Reason::Clipped));
    assert_eq!(read_at(over(&parts()), 19), refused(Reason::Wide));
    let full = format!("  {}", "w".repeat(usize::from(COLS) - 2));
    let last = edited(|p| p.sentence = texts_rows(&[&full]));
    assert_eq!(read(last), refused(Reason::Wide));
    let wrapped = edited(|p| p.sentence = texts_rows(&[&full, "  rest of it"]));
    switch_of(&step(wrapped));
}

#[test]
fn neg_a_row_under_an_option_is_wide_and_other_stray_rows_are_layout() {
    let under = edited(|p| p.opts.push(row("      because the reasons")));
    assert_eq!(read(under), refused(Reason::Wide));
    let apart = edited(|p| p.gap3 = texts_rows(&["", "  Some other row", ""]));
    let between = edited(|p| p.opts.insert(1, row("")));
    let ragged = edited(|p| {
        p.opts[1] = row("      2. No, go back");
    });
    for (n, rows) in [apart, between, ragged].into_iter().enumerate() {
        assert_eq!(read(rows), refused(Reason::Layout), "case {n}");
    }
}

#[test]
fn neg_not_two_paragraphs_equal_labels_or_two_pointers_are_layout() {
    let one = edited(|p| p.gap1.clear());
    let three = edited(|p| p.gap2 = texts_rows(&["", "  And a third paragraph", ""]));
    let no_gap = edited(|p| p.gap2.clear());
    let same = edited(|p| p.opts = texts_rows(&["  \u{276f} 1. Yes", "    2. Yes"]));
    let both = edited(|p| {
        p.opts = texts_rows(&[
            "  \u{276f} 1. Yes, switch to model-alpha",
            "  \u{276f} 2. No, go back",
        ]);
    });
    for (n, rows) in [one, three, no_gap, same, both].into_iter().enumerate() {
        assert_eq!(read(rows), refused(Reason::Layout), "case {n}");
    }
    let none = edited(|p| {
        p.opts = texts_rows(&["    1. Yes, switch to model-alpha", "    2. No, go back"]);
    });
    assert_eq!(step(none).focus, None::<Focus>);
}

#[test]
fn neg_the_nudge_title_with_this_footer_is_still_the_nudge() {
    let rows = edited(|p| {
        p.title = texts_rows(&["  Teach auto mode about your environment?"]);
    });
    assert_eq!(read(rows), refused(Reason::Layout));
}

#[test]
fn neg_a_survey_row_wins_over_switch_model() {
    let survey = edited(|p| {
        p.above = texts_rows(&["(Optional) Press [1] to tell us more", ""]);
    });
    assert_eq!(read(survey), refused(Reason::Survey));
    let trailing_ok = trailing(over(&parts()), 2);
    switch_of(&step(trailing_ok));
}
