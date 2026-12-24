//! The cases of the brief, and the port of the reader cases of `test/draft.test.js`.

mod breaks;
mod ghost_text;
mod hint;
mod lists;
mod modes;
mod no_box;
mod padded;
mod queued;
mod read;
mod rules;
mod squash;
mod support;
mod tasks;
mod unreadable;
mod wrapped;

/// One screen of each kind of box, for the hostile corpus.
pub(crate) fn corpus_screens() -> Vec<crate::screen::Screen> {
    let bash = support::Claude {
        bash: true,
        ..support::Claude::default()
    };
    let insert = support::Claude {
        insert: true,
        ..support::ghost_box("run the tests in acme-api")
    };
    vec![
        support::Claude::default().screen(),
        insert.screen(),
        bash.drawn().padded(),
        hint::corpus_screen(),
    ]
}

use support::{Claude, PROMPT, boxed, ghost_box, open, rule, txt};

use super::{Draft, DraftText, Unreadable, draft, squashed, survey_box};
use crate::fixture::{nudge, screen_of};
use crate::mode::{Footer, footer};

#[test]
fn pos_sigs_of_the_three_plain_boxes() {
    for (line, bash, sig) in [
        ("", false, "890b7bd257be8eaf"),
        ("hello", false, "e5bce2174bd2b7aa"),
        ("ls", true, "983cd43190a7817b"),
    ] {
        let claude = Claude {
            bash,
            ..boxed(&[line])
        };
        assert_eq!(open(&claude).sig.as_deref(), Some(sig), "{line:?}");
    }
}

#[test]
fn pos_a_wide_draft_reads_back_whole() {
    let line = "\u{65e5}\u{672c} ok \u{1f389}";
    let claude = Claude {
        cols: 80,
        ..boxed(&[line])
    };
    let shown = open(&claude);
    assert_eq!(shown.text, DraftText::Text(line.to_owned()));
    assert!(shown.cursor_at_end);
}

#[test]
fn pos_dim_text_in_an_empty_box_is_the_suggestion() {
    let shown = open(&ghost_box("run the tests"));
    assert_eq!(shown.text, DraftText::Empty);
    assert_eq!(shown.suggestion.as_deref(), Some("run the tests"));
    assert!(shown.ghost);
    assert_eq!(open(&ghost_box("Try \"fix lint errors\"")).suggestion, None);
}

#[test]
fn neg_a_box_that_the_cursor_is_not_in_is_no_box() {
    let mut drawn = boxed(&["hello"]).drawn();
    drawn.cursor.1 = 0;
    assert_eq!(draft(&drawn.screen()), None);
}

#[test]
fn neg_no_box_under_a_model_dialog_without_its_rule() {
    // The screen of Task 2's test, with its rule and with plain text in the rule's place.
    for above in [nudge::rule().as_str(), "text"] {
        let rows = switch_model(above);
        let mut screen = screen_of(&rows);
        screen.cursor.row = 8;
        screen.cursor.col = 2;
        assert_eq!(footer(&screen), Footer::Unknown, "{above:?}");
        assert_eq!(draft(&screen), None, "{above:?}");
        assert_eq!(survey_box(&screen), None, "{above:?}");
        let mut alone = screen_of(&rows[7..]);
        alone.cursor.row = 1;
        alone.cursor.col = 2;
        assert!(draft(&alone).is_some(), "the box without the question");
    }
}

fn switch_model(rule_row: &str) -> Vec<String> {
    let rule = nudge::rule();
    [
        "text",
        rule_row,
        "Switch model?",
        "  body",
        "\u{276f} 1. Yes",
        "  2. No",
        nudge::FOOT,
        &rule,
        "\u{276f}",
        &rule,
        nudge::MODE,
    ]
    .map(str::to_owned)
    .to_vec()
}

#[test]
fn neg_no_box_under_the_nudge() {
    let rows = nudge::nudge();
    let glyph = rows.iter().rposition(|row| row == "\u{276f}");
    let glyph = glyph.expect("a box row");
    let mut screen = screen_of(&rows);
    screen.cursor.row = u16::try_from(glyph).expect("few rows");
    screen.cursor.col = 2;
    assert_eq!(footer(&screen), Footer::Unknown);
    assert_eq!(draft(&screen), None);
    let mut alone = screen_of(&rows[glyph - 1..]);
    alone.cursor.row = 1;
    alone.cursor.col = 2;
    assert!(draft(&alone).is_some(), "the box without the nudge");
}

#[test]
fn neg_no_box_under_a_dialog_when_the_mode_line_holds_a_no_break_space() {
    let nudge = nudge::nudge();
    let dialogs = [
        ("nudge", nudge),
        ("model with rule", switch_model(&nudge::rule())),
        ("model without rule", switch_model("text")),
    ];
    for (name, rows) in dialogs {
        let glyph = rows.iter().rposition(|row| row == "\u{276f}");
        let glyph = glyph.expect("a box row");
        for (from, to) in [
            ("-- INSERT --", "-- INSERT\u{a0}--"),
            ("auto mode on", "auto\u{a0}mode on"),
        ] {
            let mut rows = rows.clone();
            let last = rows.len() - 1;
            rows[last] = rows[last].replace(from, to);
            assert!(rows[last].contains(to), "{name} {from}");
            let mut screen = screen_of(&rows);
            screen.cursor.row = u16::try_from(glyph).expect("few rows");
            screen.cursor.col = 2;
            assert_eq!(draft(&screen), None, "{name} {to:?}");
            assert_eq!(survey_box(&screen), None, "{name} {to:?}");
            assert_eq!(squashed(&screen), None, "{name} {to:?}");
            let mut alone = screen_of(&rows[glyph - 1..]);
            alone.cursor.row = 1;
            alone.cursor.col = 2;
            assert!(draft(&alone).is_some(), "{name} {to:?} box alone");
            assert!(survey_box(&alone).is_some(), "{name} {to:?} box alone");
            assert!(squashed(&alone).is_some(), "{name} {to:?} box alone");
        }
    }
}

#[test]
fn neg_a_pasted_placeholder_is_unreadable() {
    let shown = open(&boxed(&["[Pasted text #1 +20 lines]"]));
    assert_eq!(shown.text, DraftText::Unreadable(Unreadable::Pasted));
    assert_eq!(shown.sig, None);
}

#[test]
fn neg_no_box_while_the_survey_takes_digits() {
    let mut drawn = boxed(&["hello"]).drawn();
    drawn.rows.insert(
        0,
        txt("\u{25cf} How is Claude doing this session? (optional)"),
    );
    drawn
        .rows
        .insert(1, txt("  1: Bad    2: Fine    3: Good    0: Dismiss"));
    drawn.cursor.1 += 2;
    let screen = drawn.screen();
    assert_eq!(draft(&screen), None);
    let shown = survey_box(&screen).expect("the box behind the survey");
    assert_eq!(shown.text, DraftText::Text("hello".to_owned()));
}

#[test]
fn neg_debug_of_the_squash_prints_no_text() {
    let shown = squashed(&boxed(&["secret words"]).screen()).expect("a box with rows");
    assert_eq!(
        format!("{shown:?}"),
        "Squashed { text: \"..\", ghost: false }"
    );
}

#[test]
fn neg_debug_does_not_print_what_the_user_typed_or_claude_suggests() {
    let typed = DraftText::Text("secret words".to_owned());
    assert_eq!(format!("{typed:?}"), "Text(..)");
    assert_eq!(format!("{:?}", DraftText::Empty), "Empty");
    assert_eq!(
        format!("{:?}", DraftText::Unreadable(Unreadable::Tall)),
        "Unreadable(Tall)"
    );
    let shown: [Draft; 2] = [
        open(&boxed(&["secret words"])),
        open(&ghost_box("secret words")),
    ];
    for draft in shown {
        let printed = format!("{draft:?}");
        assert!(!printed.contains("secret"), "{printed}");
    }
}

#[test]
fn pos_a_no_break_space_in_the_mode_line_does_not_hide_the_mode() {
    let mut drawn = Claude {
        insert: true,
        ..boxed(&["hello"])
    }
    .drawn();
    let last = drawn.rows.len() - 1;
    for (text, _) in &mut drawn.rows[last] {
        *text = text.replace("-- INSERT --", "--\u{a0}INSERT\u{a0}--");
    }
    assert!(draft(&drawn.screen()).is_some());
}

#[test]
fn neg_no_box_without_two_rules_on_a_screen_of_one() {
    let mut screen = screen_of(&["\u{276f}\u{a0}hi"]);
    screen.cursor.row = 0;
    assert_eq!(draft(&screen), None);
    let drawn = vec![rule(120), txt(PROMPT)];
    let claude = support::Drawn {
        cols: 120,
        rows: drawn,
        cursor: (2, 1),
    };
    assert_eq!(draft(&claude.screen()), None);
}
