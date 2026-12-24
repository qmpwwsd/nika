//! The permission prompt: the named cases of the plan and map row M6 (`promptFromRows`).

mod bypass;
mod top_row;

use super::{Prompt, permission_prompt};
use crate::fixture::{screen, screen_of, spans};
use crate::footer::PROMPT_ROWS;
use crate::screen::{Color, Screen, Style};

const PROMPT: [&str; 5] = [
    "Edit file notes.txt",
    " Do you want to proceed?",
    " \u{276f} 1. Yes",
    "   2. No",
    " Esc to cancel",
];
const HINT: &str = "Esc to cancel \u{b7} Tab to amend";

fn labels(prompt: &Prompt) -> Vec<(u8, &str)> {
    prompt
        .options
        .iter()
        .map(|option| (option.n, option.label.as_str()))
        .collect()
}

fn read<S: AsRef<str>>(rows: &[S]) -> Option<Prompt> {
    permission_prompt(&screen_of(rows))
}

/// Question, option 1, `wrapped` rows of its label, option 2 and the hint: `wrapped` + 4 rows.
fn tall(wrapped: usize) -> Vec<String> {
    let mut rows = vec!["Proceed?".to_owned(), "1. Yes".to_owned()];
    rows.extend((0..wrapped).map(|i| format!("     wrapped {i}")));
    rows.extend(["2. No".to_owned(), HINT.to_owned()]);
    rows
}

/// `count` options, each row indented by `pad`, under a question and over the hint.
fn listed(count: usize, pad: &str) -> Vec<String> {
    let mut rows = vec!["Proceed?".to_owned()];
    rows.extend((1..=count).map(|i| format!("{pad}{i}. Option {i}")));
    rows.push(HINT.to_owned());
    rows
}

#[test]
fn pos_a_prompt_reads_with_its_question_options_and_sig() {
    let p = read(&PROMPT).unwrap();
    assert_eq!(p.question, "Do you want to proceed?");
    assert_eq!(labels(&p), [(1, "Yes"), (2, "No")]);
    assert_eq!(p.sig, "9170f8591a18382e");
    assert!(!p.bypass);
    assert_eq!(p.top, 1);
}

#[test]
fn neg_a_quoted_prompt_above_an_input_box_is_none() {
    let rule = "\u{2500}".repeat(120);
    let mut rows: Vec<&str> = PROMPT.to_vec();
    rows.extend([
        rule.as_str(),
        "\u{276f}\u{a0}",
        rule.as_str(),
        "  \u{23f5}\u{23f5} auto mode on",
    ]);
    assert_eq!(read(&rows), None);
}

#[test]
fn neg_one_option_or_a_gap_in_the_numbers_is_no_prompt() {
    assert_eq!(read(&["Proceed?", "1. Yes", HINT]), None);
    assert_eq!(read(&["Proceed?", "1. Yes", "3. No", HINT]), None);
}

// M6.

#[test]
fn pos_a_four_option_prompt_joins_its_wrapped_label() {
    let dashes = "\u{254c}".repeat(8);
    let p = read(&[
        "Bash command",
        "Run the build script",
        &dashes,
        "npm run build",
        &dashes,
        "Do you want to proceed?",
        "\u{276f} 1. Yes",
        "  2. Yes, and always allow access to demo from this",
        "     project",
        "  3. Yes, and switch to auto mode \u{b7} auto mode handles these prompts for you",
        "  4. No",
        HINT,
    ])
    .unwrap();
    assert_eq!(p.question, "Do you want to proceed?");
    assert_eq!(
        labels(&p),
        [
            (1, "Yes"),
            (2, "Yes, and always allow access to demo from this project"),
            (
                3,
                "Yes, and switch to auto mode \u{b7} auto mode handles these prompts for you"
            ),
            (4, "No"),
        ]
    );
}

#[test]
fn pos_labels_are_cut_at_eighty_characters() {
    let long = format!("\u{276f} 1. Yes, and allow {}", "x".repeat(200));
    let p = read(&["Edit file?", &long, "  2. Yes, all edits", "  3. No", HINT]).unwrap();
    let found = labels(&p);
    assert_eq!(found.iter().map(|o| o.0).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(found[0].1.chars().count(), 80);
    assert!(found[0].1.starts_with("Yes, and allow xxx"));
    assert_eq!(found[1..], [(2, "Yes, all edits"), (3, "No")]);
}

#[test]
fn pos_a_two_option_prompt_reads() {
    let p = read(&["Proceed?", "\u{276f} 1. Yes", "  2. No", HINT]).unwrap();
    assert_eq!(p.question, "Proceed?");
    assert_eq!(labels(&p), [(1, "Yes"), (2, "No")]);
}

#[test]
fn pos_the_pointer_may_sit_on_any_option() {
    let p = read(&["Proceed?", "  1. Yes", "\u{276f} 2. No", "Esc to cancel"]).unwrap();
    assert_eq!(labels(&p), [(1, "Yes"), (2, "No")]);
}

#[test]
fn pos_blank_rows_after_the_hint_are_ignored_and_the_question_is_cut() {
    let question = format!("{}?", "Q".repeat(250));
    let p = read(&[&question, "1. Yes", "2. No", HINT, "", "  "]).unwrap();
    assert_eq!(p.question.chars().count(), 200);
    assert_eq!(p.options.len(), 2);
}

#[test]
fn pos_a_prompt_drawn_in_colours_reads() {
    let plain = Style::default();
    let cyan = Style {
        fg: Color::Index(6),
        ..plain
    };
    let line = |text: &str| spans(&[(text, plain)]);
    let shown: Screen = screen(
        80,
        vec![
            line("old"),
            line(" Proceed?"),
            spans(&[(" ", plain), ("\u{276f} 1. Yes", cyan)]),
            line("   2. No"),
            line(&format!(" {HINT}")),
        ],
        None,
    );
    let p = permission_prompt(&shown).unwrap();
    assert_eq!(p.question, "Proceed?");
    assert_eq!(labels(&p), [(1, "Yes"), (2, "No")]);
}

#[test]
fn neg_a_numbered_list_without_a_question_is_no_prompt() {
    let boxed = [
        "Steps:",
        "1. Install",
        "2. Build",
        "",
        "\u{2502} > \u{2502}",
        "? for shortcuts",
    ];
    assert_eq!(read(&boxed), None);
    assert_eq!(read(&["Steps:", "1. Install", "2. Build", HINT]), None);
    assert_eq!(read(&["1. Yes", "2. No", HINT]), None);
}

#[test]
fn neg_without_the_closing_hint_there_is_no_prompt() {
    assert_eq!(read(&["Proceed?", "\u{276f} 1. Yes", "  2. No"]), None);
    assert_eq!(read(&["Proceed?", "1. Yes", "2. No", "Tab to amend"]), None);
}

#[test]
fn neg_options_not_consecutive_from_one_are_no_prompt() {
    for options in [
        &["1. Yes", "3. No"][..],
        &["2. Yes", "3. No"],
        &["1. Yes", "1. No"],
        &["1. Yes", "3. Maybe", "2. No"],
    ] {
        let rows = [&["Proceed?"][..], options, &[HINT]].concat();
        assert_eq!(read(&rows), None, "{options:?}");
    }
}

#[test]
fn neg_fewer_than_two_options_are_no_prompt() {
    assert_eq!(read(&["Proceed?", "1. Yes", HINT]), None);
}

#[test]
fn neg_a_question_that_does_not_end_in_a_question_mark_is_no_prompt() {
    assert_eq!(read(&["Proceed", "1. Yes", "2. No", HINT]), None);
    assert_eq!(read(&["Proceed? yes", "1. Yes", "2. No", HINT]), None);
}

#[test]
fn neg_an_unindented_row_between_options_is_no_prompt() {
    assert_eq!(read(&["Proceed?", "1. Yes", "stray", "2. No", HINT]), None);
}

#[test]
fn neg_an_empty_label_is_no_prompt() {
    assert_eq!(read(&["Proceed?", "1. Yes", "2.   ", HINT]), None);
    assert_eq!(read(&["Proceed?", "1. \u{7}\u{202e}", "2. No", HINT]), None);
}

// `Row::text` cuts the trailing spaces that 0.x captured, so a bare number must refuse.
#[test]
fn neg_a_number_and_a_dot_alone_on_a_padded_screen_is_no_prompt() {
    for last in ["  3.", "  3.   ", "\u{276f} 3."] {
        let rows = [
            "Proceed?",
            "\u{276f} 1. Yes",
            "  2. No",
            last,
            "Esc to cancel",
        ]
        .map(|row| format!("{row:<120}"));
        assert_eq!(read(&rows), None, "{last:?}");
    }
}

#[test]
fn neg_control_characters_and_bidi_marks_are_removed() {
    let p = read(&[
        "Run it\u{202e}\u{7}?",
        "1. Yes\u{202e}\u{7} proceed\u{200b} now",
        "2. N\u{1b}o",
        HINT,
    ])
    .unwrap();
    assert_eq!(p.question, "Run it ?");
    assert_eq!(labels(&p), [(1, "Yes proceed now"), (2, "N o")]);
}

#[test]
fn neg_the_folder_trust_dialog_is_no_prompt() {
    let rows = [
        "Do you trust the files in this folder?",
        "\u{276f} Yes, I trust this folder",
        "  No, exit",
        "Enter to confirm \u{b7} Esc to cancel",
    ];
    assert_eq!(read(&rows), None);
}

#[test]
fn neg_a_row_below_the_hint_is_no_prompt() {
    let prompt = ["Proceed?", "1. Yes", "2. No", HINT];
    assert!(read(&prompt).is_some());
    let below = |tail: &[&str]| read(&[&prompt[..], tail].concat());
    let boxed = [
        "\u{2502} > \u{2502}",
        "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
        "\u{23f8} manual mode on",
    ];
    assert_eq!(below(&boxed), None);
    assert_eq!(below(&["x"]), None);
    assert_eq!(below(&["", "x", ""]), None);
    assert_eq!(below(&[HINT, "x"]), None);
}

#[test]
fn neg_the_question_must_lie_within_the_window() {
    let older = |block: Vec<String>| [vec!["older row".to_owned()], block].concat();
    let exact = read(&older(tall(PROMPT_ROWS - 4))).unwrap();
    assert_eq!(exact.options.len(), 2);
    assert!(
        exact.options[0]
            .label
            .starts_with("Yes wrapped 0 wrapped 1")
    );
    assert_eq!(read(&older(tall(PROMPT_ROWS - 3))), None);
    let mut spread = vec![String::new()];
    for row in tall(PROMPT_ROWS - 4) {
        spread.extend([row, String::new()]);
    }
    assert!(read(&spread).is_some());
}

#[test]
fn neg_option_numbers_are_one_digit() {
    assert_eq!(read(&listed(9, "")).map(|p| p.options.len()), Some(9));
    for rows in [listed(10, ""), listed(11, ""), listed(11, "  ")] {
        assert_eq!(read(&rows), None, "{}", rows.len());
    }
    let mut glued = listed(9, "");
    glued.insert(10, "  10. Option 10".to_owned());
    assert_eq!(read(&glued), None);
}

#[test]
fn neg_debug_of_a_prompt_prints_no_text() {
    let out = format!("{:?}", read(&PROMPT).unwrap());
    for text in ["proceed", "Yes", "No\""] {
        assert!(!out.contains(text), "{text}: {out}");
    }
    assert!(out.contains("question_chars: 23"), "{out}");
}

#[test]
fn neg_debug_of_a_prompt_option_prints_no_text() {
    let option = read(&PROMPT).unwrap().options.remove(0);
    assert_eq!(
        format!("{option:?}"),
        "PromptOption { n: 1, label_chars: 3, .. }"
    );
}

#[test]
fn neg_an_empty_or_blank_screen_is_no_prompt() {
    assert_eq!(read::<&str>(&[]), None);
    assert_eq!(read(&["", ""]), None);
}
