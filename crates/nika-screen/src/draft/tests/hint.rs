//! D22: the box under Claude's paste hint.

use super::support::{At, Claude, Drawn, boxed, fg, open, rule, styled, txt};
use crate::draft::{BoxMode, Draft, DraftText, Unreadable, draft, pasted_hint_draft};
use crate::fixture::nudge;

const HINT: &str = "  paste again to expand";

/// The screen without its status line: with its mode line, and with `row` in its place and
/// `below` under it.
fn screens(claude: &Claude, row: &str, below: &[&str]) -> (Drawn, Drawn) {
    let mut after = claude.drawn();
    after.rows.remove(after.rows.len() - 2);
    let mut hint = after.clone();
    hint.rows.pop();
    hint.rows.push(styled(&[(row, fg(246))]));
    hint.rows.extend(below.iter().map(|row| txt(row)));
    (after, hint)
}

fn hinted(claude: &Claude, row: &str, below: &[&str]) -> Option<Draft> {
    pasted_hint_draft(&screens(claude, row, below).1.screen())
}

fn plain(line: &str) -> Option<Draft> {
    hinted(&boxed(&[line]), HINT, &[])
}

/// A pasted box under the hint, for the hostile corpus.
pub(super) fn corpus_screen() -> crate::screen::Screen {
    screens(&boxed(&["[Pasted text #6]"]), HINT, &[]).1.screen()
}

#[test]
fn pos_a_pasted_box_under_the_hint_reads_as_it_does_once_the_hint_has_gone() {
    for line in ["[Pasted text #11]", "[Pasted text #12 +6 lines]"] {
        let claude = boxed(&[line]);
        let (after, hint) = screens(&claude, HINT, &[]);
        for padded in [false, true] {
            let build = |d: &Drawn| if padded { d.padded() } else { d.screen() };
            let want = draft(&build(&after)).expect("a box");
            assert_eq!(want.text, DraftText::Unreadable(Unreadable::Pasted));
            assert_eq!(draft(&build(&hint)), None, "{line} {padded}");
            let got = pasted_hint_draft(&build(&hint));
            assert_eq!(got, Some(want), "{line} {padded}");
        }
        assert_eq!(open(&claude).mode, BoxMode::Prompt);
    }
}

#[test]
fn pos_a_session_name_and_spaces_around_the_hint_read_too() {
    let named = Claude {
        label: Some("tidy-run"),
        ..boxed(&["[Pasted text #6 +3 lines]"])
    };
    assert!(hinted(&named, HINT, &[]).is_some());
    let claude = boxed(&["[Pasted text #6]"]);
    assert!(hinted(&claude, &format!("{HINT}   "), &[]).is_some());
    assert!(hinted(&claude, "paste again to expand", &[]).is_some());
}

#[test]
fn pos_a_no_break_space_in_the_hint_row_reads_as_a_space() {
    let claude = boxed(&["[Pasted text #6]"]);
    assert!(hinted(&claude, "  paste again to\u{a0}expand", &[]).is_some());
}

#[test]
fn neg_the_hint_under_any_other_box_is_none() {
    assert_eq!(plain("tidy the build script"), None);
    assert_eq!(plain("[Image #2]"), None);
    assert_eq!(plain("see [Pasted text #11] first"), None);
    let bash = Claude {
        bash: true,
        ..boxed(&["[Pasted text #11]"])
    };
    assert_eq!(hinted(&bash, HINT, &[]), None);
    assert_eq!(plain("1. Yes"), None);
}

#[test]
fn neg_two_box_rows_are_none() {
    for second in ["and the rest", "", "[Pasted text #12]"] {
        let claude = boxed(&["[Pasted text #11]", second]);
        assert_eq!(hinted(&claude, HINT, &[]), None, "{second:?}");
    }
}

#[test]
fn neg_a_row_below_the_hint_or_a_hint_not_under_the_rule_is_none() {
    let claude = boxed(&["[Pasted text #11]"]);
    assert_eq!(hinted(&claude, HINT, &["  something else"]), None);
    assert_eq!(hinted(&claude, HINT, &["", "  something else"]), None);
    let (_, mut hint) = screens(&claude, HINT, &[]);
    let at = hint.rows.len() - 1;
    hint.rows.insert(at, txt("  acme-api  master"));
    assert_eq!(pasted_hint_draft(&hint.screen()), None);
}

#[test]
fn neg_a_missing_rule_is_none() {
    let (_, hint) = screens(&boxed(&["[Pasted text #11]"]), HINT, &[]);
    assert_eq!(hint.rows[0], rule(120));
    let mut upper = hint.clone();
    upper.rows.remove(0);
    upper.cursor.1 -= 1;
    assert_eq!(pasted_hint_draft(&upper.screen()), None);
    let mut lower = hint;
    lower.rows.remove(2);
    assert_eq!(pasted_hint_draft(&lower.screen()), None);
}

#[test]
fn neg_other_words_on_the_hint_row_are_none() {
    for row in [
        "  paste again to expand (ctrl+o)",
        "  press paste again to expand",
        "   paste again to expand",
        "  -- INSERT -- paste again to expand",
        "  paste again to expan",
        "  Paste again to expand",
    ] {
        assert_eq!(
            hinted(&boxed(&["[Pasted text #11]"]), row, &[]),
            None,
            "{row:?}"
        );
    }
}

#[test]
fn neg_no_hint_is_none() {
    let claude = boxed(&["[Pasted text #11]"]);
    assert_eq!(
        hinted(&claude, "  some footer nobody recognises", &[]),
        None
    );
    let (after, _) = screens(&claude, HINT, &[]);
    assert_eq!(pasted_hint_draft(&after.screen()), None);
}

#[test]
fn neg_a_cursor_outside_the_box_is_none() {
    let claude = boxed(&["[Pasted text #11]"]);
    let (_, mut hint) = screens(&claude, HINT, &[]);
    for y in [0, 2, 3, u16::MAX] {
        hint.cursor = (2, y);
        assert_eq!(pasted_hint_draft(&hint.screen()), None, "y {y}");
    }
    let mut at_x = claude;
    at_x.at = At {
        x: Some(2),
        ..At::default()
    };
    assert!(hinted(&at_x, HINT, &[]).is_some());
}

#[test]
fn neg_the_survey_or_a_permission_prompt_is_none() {
    let (_, hint) = screens(&boxed(&["[Pasted text #11]"]), HINT, &[]);
    let mut survey = hint.clone();
    survey.rows.splice(
        0..0,
        [
            txt("\u{25cf} How is Claude doing this session? (optional)"),
            txt("  1: Bad    2: Fine   3: Good   0: Dismiss"),
            txt(""),
        ],
    );
    survey.cursor.1 += 3;
    assert_eq!(pasted_hint_draft(&survey.screen()), None);
    let mut prompt = hint;
    for row in [
        "",
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. No",
        "Esc to cancel \u{b7} Tab to amend",
    ] {
        prompt.rows.push(txt(row));
    }
    assert_eq!(pasted_hint_draft(&prompt.screen()), None);
}

#[test]
fn neg_a_history_label_or_an_empty_screen_is_none() {
    let history = Claude {
        label: Some("History 2/9"),
        ..boxed(&["[Pasted text #11]"])
    };
    assert_eq!(hinted(&history, HINT, &[]), None);
    let none = Drawn {
        cols: 120,
        rows: Vec::new(),
        cursor: (0, 0),
    };
    assert_eq!(pasted_hint_draft(&none.screen()), None);
}

#[test]
fn neg_the_nudge_or_the_model_question_above_the_hinted_box_is_none() {
    let inside = ["\u{276f}\u{a0}[Pasted text #1]".to_owned()];
    let line = nudge::rule();
    for above in [line.as_str(), "text"] {
        let rows = [
            "text",
            above,
            "Switch model?",
            "  body",
            "\u{276f} 1. Yes",
            "  2. No",
            nudge::FOOT,
            &line,
            &inside[0],
            &line,
            HINT,
        ];
        let mut screen = crate::fixture::screen_of(&rows);
        screen.cursor.row = 8;
        assert_eq!(pasted_hint_draft(&screen), None, "{above:?}");
        let mut alone = crate::fixture::screen_of(&rows[7..]);
        alone.cursor.row = 1;
        assert!(pasted_hint_draft(&alone).is_some(), "the control");
    }
    let rows = nudge::nudge_of(&inside, &[], HINT);
    let mut screen = crate::fixture::screen_of(&rows);
    let at = rows.iter().position(|row| *row == inside[0]);
    screen.cursor.row = u16::try_from(at.expect("the box row")).expect("few rows");
    assert_eq!(pasted_hint_draft(&screen), None);
}
