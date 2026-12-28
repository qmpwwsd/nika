//! The signature of a reading: two screens on which the same key does something else give two
//! signatures, one pair of drawings per part.

use super::{Ask, BoxText, INSERT, ModeLine, Reading, Scene, Setup};
use super::{boxed, draft, read, read_at, reading_of, rule};

mod dialog;

const PTR: &str = "\u{276f}";

fn pointer(on: bool) -> &'static str {
    if on { PTR } else { " " }
}

#[test]
fn pos_the_sig_changes_with_the_pointer_of_a_prompt() {
    let prompt = |at| {
        read(&[
            "Do you want to proceed?",
            &format!("{} 1. Yes", pointer(at == 1)),
            &format!("{} 2. No", pointer(at == 2)),
            "",
            "Esc to cancel",
        ])
    };
    assert_eq!(prompt(1).ask, Some(Ask::Prompt { bypass: false }));
    assert_ne!(prompt(1).sig, prompt(2).sig);
}

/// The trust or imports question with `above` over its rule.
fn confirm(above: &[&str], title: &str, pointed: usize) -> Reading {
    let line = rule();
    let mut rows = above.to_vec();
    let no = format!("  {} No, exit", pointer(pointed == 1));
    let yes = format!("  {} Yes, go on", pointer(pointed == 2));
    rows.extend([
        &line,
        title,
        "",
        &no,
        &yes,
        "  enter to confirm \u{b7} esc to disable",
    ]);
    let reading = read(&rows);
    assert_eq!(reading.ask, Some(Ask::Confirm), "{title}");
    reading
}

#[test]
fn pos_two_confirm_questions_and_two_pointers_give_two_sigs() {
    let trust = confirm(&[], "  Trust this folder?", 1).sig;
    assert_ne!(trust, confirm(&[], "  Allow external imports?", 1).sig);
    assert_ne!(trust, confirm(&[], "  Trust this folder?", 2).sig);
    assert_eq!(trust, confirm(&[], "  Trust this folder?", 1).sig);
}

#[test]
fn pos_a_row_far_above_a_confirm_question_is_signed() {
    let below: Vec<String> = (0..15).map(|n| format!("filler {n}")).collect();
    let with = |first: &str| {
        let mut above = vec![first];
        above.extend(below.iter().map(String::as_str));
        confirm(&above, "  Trust this folder?", 1).sig
    };
    assert_ne!(with("one output"), with("another output"));
}

/// An unread dialog with its pointer on option `at`, both options far above the footer.
fn tall(at: usize) -> Reading {
    let option = |number: usize, label: &str| {
        let mut rows = vec![format!("{} {number}. {label}", pointer(at == number))];
        rows.extend((0..16).map(|n| format!("     about {label} {n}")));
        rows
    };
    let mut rows = [option(1, "Keep"), option(2, "Delete")].concat();
    rows.extend([rule(), "  3. Chat about this".to_owned(), String::new()]);
    rows.push("Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel".into());
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let reading = read(&rows);
    assert_eq!(reading.ask, Some(Ask::Unread { notes_open: false }));
    reading
}

#[test]
fn pos_two_pointers_of_a_tall_unread_dialog_give_two_sigs() {
    assert_ne!(tall(1).sig, tall(2).sig);
    assert_eq!(tall(1).sig, tall(1).sig);
}

/// A dialog nika cannot read: the cut-off end of a question with `last` as its last option.
fn cut_off(last: &str) -> Reading {
    let line = rule();
    let reading = read(&[
        last,
        &line,
        "  4. Chat about this",
        "",
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel",
    ]);
    assert_eq!(reading.ask, Some(Ask::Unread { notes_open: false }));
    reading
}

#[test]
fn pos_two_unread_dialogs_give_two_sigs() {
    let one = cut_off("  3. Keep the file").sig;
    assert_ne!(one, cut_off("  3. Delete the file").sig);
}

/// An unreadable box of pasted text `number`, under `above`.
fn pasted(above: &str, number: usize) -> Reading {
    let text = format!("\u{276f}\u{a0}[Pasted text #{number} +9 lines]");
    let line = rule();
    let cursor = text.chars().count() + 1;
    let reading = read_at(&[above, &line, &text, &line, INSERT], (3, cursor));
    let held = reading.input.as_ref().map(|input| input.text.clone());
    assert_eq!(held, Some(BoxText::Unreadable));
    reading
}

#[test]
fn pos_two_unreadable_boxes_give_two_sigs_and_output_above_them_none() {
    let one = pasted("one output", 1).sig;
    assert_ne!(one, pasted("one output", 2).sig);
    assert_eq!(one, pasted("another output", 1).sig);
}

#[test]
fn pos_the_sig_changes_with_the_vim_mode_alone() {
    let plain = "  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)";
    let one = boxed(&["\u{276f}\u{a0}hello"], INSERT, &[]);
    let other = boxed(&["\u{276f}\u{a0}hello"], plain, &[]);
    assert_eq!((&one.input, one.footer), (&other.input, other.footer));
    assert_ne!(one.sig, other.sig);
}

#[test]
fn pos_the_sig_changes_with_the_cursor_leaving_the_end_alone() {
    let line = rule();
    let at = |col| read_at(&[&line, "\u{276f}\u{a0}hello", &line, INSERT], (2, col));
    let (end, inside) = (at(8), at(4));
    let parts = |reading: &Reading| {
        let input = reading.input.clone().expect("a box");
        (input.sig, input.ghost, input.cursor_at_end)
    };
    let (sig, ghost, at_end) = parts(&end);
    assert_eq!(parts(&inside), (sig, ghost, !at_end));
    assert_ne!(end.sig, inside.sig);
}

#[test]
fn pos_the_sig_changes_with_a_ghost_alone() {
    let ghost = |ghost: Option<&str>| {
        reading_of(Setup {
            ghost: ghost.map(str::to_owned),
            ..draft("abc")
        })
    };
    let (none, some) = (ghost(None), ghost(Some(" more")));
    let parts = |reading: &Reading| {
        let input = reading.input.clone().expect("a box");
        (input.sig, input.cursor_at_end, input.ghost)
    };
    let (sig, at_end, shown) = parts(&none);
    assert_eq!(parts(&some), (sig, at_end, !shown));
    assert_ne!(none.sig, some.sig);
}

/// A screen with an empty box that the cursor is not in, so that it is no box, under `above`.
fn parked(above: &[&str]) -> Reading {
    let line = rule();
    let mut rows = above.to_vec();
    rows.extend([
        line.as_str(),
        "\u{276f}\u{a0}",
        &line,
        "  \u{23f8} plan mode on (shift+tab to cycle)",
    ]);
    let reading = read_at(&rows, (1, 1));
    assert_eq!(reading.input, None);
    reading
}

#[test]
fn pos_the_sig_changes_with_the_survey_alone() {
    let survey = parked(&[
        "How is Claude doing this session? (optional)",
        "  1: Bad  2: Fine  3: Good  0: Dismiss",
    ]);
    let none = parked(&["one row", "another row"]);
    assert!(survey.survey && !none.survey);
    assert_ne!(survey.sig, none.sig);
}

#[test]
fn pos_the_row_after_a_rating_reads_as_the_survey() {
    let rated = parked(&["(Optional) Press [1] to tell us more"]);
    assert!(rated.survey);
    assert_ne!(rated.sig, parked(&["one row"]).sig);
}

#[test]
fn pos_the_sig_changes_with_the_history_search_alone() {
    let search = read(&["Filter history", "Esc i / for slash commands"]);
    let none = read(&["Filter history", "nothing to search"]);
    assert!(search.history && !none.history);
    assert_eq!((search.footer, &search.input), (none.footer, &none.input));
    assert_ne!(search.sig, none.sig);
}

#[test]
fn pos_the_sig_changes_with_a_mention_of_bypass_alone() {
    let with = |above: &str| {
        reading_of(Setup {
            scene: Scene::Rows {
                above: vec![above.to_owned()],
                footer: vec!["  \u{23f8} plan mode on".to_owned()],
            },
            mode: ModeLine::Plan,
            ..draft("abc")
        })
    };
    let (none, named) = (with("one row"), with("bypass the cache"));
    assert!(named.bypass_window && !none.bypass_window);
    assert_eq!((none.footer, &none.input), (named.footer, &named.input));
    assert_ne!(none.sig, named.sig);
}
