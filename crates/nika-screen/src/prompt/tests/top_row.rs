//! Map row M22 (`promptTopRow`): the screen row of the question. The case on the exports of the
//! JS module has no Rust counterpart.

use super::{HINT, PROMPT_ROWS, labels, read, tall};
use crate::fixture::tasks::{Tasks, task_screen};
use crate::footer::last_non_blank;

const BASH: [&str; 11] = [
    "Bash command",
    "Run the build script",
    "\u{254c}\u{254c}\u{254c}\u{254c}",
    "npm run build",
    "\u{254c}\u{254c}\u{254c}\u{254c}",
    "Do you want to proceed?",
    "\u{276f} 1. Yes",
    "  2. Yes, and always allow access to demo from this",
    "     project",
    "  3. No",
    HINT,
];
const QUESTION: usize = 5;

fn top<S: AsRef<str>>(rows: &[S]) -> Option<usize> {
    read(rows).map(|p| p.top)
}

fn bash() -> Vec<String> {
    BASH.iter().map(|row| (*row).to_owned()).collect()
}

fn with(tail: &[String]) -> Vec<String> {
    [bash(), tail.to_vec()].concat()
}

#[test]
fn pos_the_top_is_the_row_of_the_question() {
    assert_eq!(top(&BASH), Some(QUESTION));
    assert_eq!(BASH[QUESTION], "Do you want to proceed?");
    let short = ["Proceed?", "\u{276f} 1. Yes", "  2. No", HINT];
    assert_eq!(top(&short), Some(0));
}

#[test]
fn pos_rows_above_and_blank_rows_between_map_back_to_screen_rows() {
    let above: Vec<String> = (0..30).map(|i| format!("transcript line {i}")).collect();
    assert_eq!(top(&[above, bash()].concat()), Some(30 + QUESTION));
    let spread = [
        "x",
        "Bash command",
        "",
        "  npm run build",
        "",
        "Do you want to proceed?",
        "",
        "\u{276f} 1. Yes",
        "",
        "  2. No",
        "",
        HINT,
    ];
    assert_eq!(top(&spread), Some(5));
    let blanks = [String::new(), "  ".to_owned(), String::new()];
    assert_eq!(top(&with(&blanks)), Some(QUESTION));
}

#[test]
fn pos_the_block_under_a_prompt_does_not_move_the_top() {
    for named in [true, false] {
        for blank in [usize::from(!named), 3, 11] {
            let tasks = Tasks {
                blank: Some(blank),
                ..Tasks::named(named)
            };
            assert_eq!(top(&with(&tasks.rows())), Some(QUESTION), "{named} {blank}");
        }
    }
    let rule = Tasks::bare().rows()[0].clone();
    assert_eq!(top(&with(&[String::new(), rule])), Some(QUESTION));
    let screen = task_screen(&bash(), 45, true);
    assert_eq!(top(&screen), Some(12 + QUESTION));
}

#[test]
fn pos_a_question_that_is_the_oldest_row_of_the_window_is_found() {
    let older = vec!["older row".to_owned(), String::new()];
    assert_eq!(top(&[older, tall(PROMPT_ROWS - 4)].concat()), Some(2));
}

#[test]
fn pos_the_prompt_and_the_window_read_as_before() {
    let p = read(&BASH).unwrap();
    assert_eq!(p.question, "Do you want to proceed?");
    assert_eq!(
        labels(&p),
        [
            (1, "Yes"),
            (2, "Yes, and always allow access to demo from this project"),
            (3, "No"),
        ]
    );
    assert_eq!(last_non_blank(&bash(), 99), bash());
    assert_eq!(last_non_blank(&bash(), 0), Vec::<String>::new());
}

#[test]
fn neg_there_is_no_top_without_a_prompt() {
    for rows in [
        &["Steps:", "1. Install", "2. Build", HINT][..],
        &["Proceed?", "1. Yes", "3. No", HINT],
        &["Proceed?", "1. Yes", HINT],
        &["Proceed", "1. Yes", "2. No", HINT],
        &["Proceed?", "\u{276f} 1. Yes", "  2. No"],
        &["1. Yes", "2. No", HINT],
        &[
            "transcript",
            "\u{2502} > \u{2502}",
            "\u{23f5}\u{23f5} auto mode on",
        ],
    ] {
        assert_eq!(top(rows), None, "{rows:?}");
    }
}

#[test]
fn neg_there_is_no_top_for_a_stale_prompt_or_one_out_of_the_window() {
    let prompt = ["Proceed?", "1. Yes", "2. No", HINT];
    assert!(top(&prompt).is_some());
    let boxed = [
        "\u{2502} > \u{2502}",
        "\u{2570}\u{2500}\u{2500}\u{256f}",
        "\u{23f8} manual mode on",
    ];
    assert_eq!(top(&[&prompt[..], &boxed].concat()), None);
    assert_eq!(top(&[&prompt[..], &["x"]].concat()), None);
    let trust = [
        "Do you trust the files in this folder?",
        "\u{276f} Yes, I trust this folder",
        "  No, exit",
        "Enter to confirm \u{b7} Esc to cancel",
    ];
    assert_eq!(top(&trust), None);
    let mut old: Vec<String> = prompt.iter().map(|row| (*row).to_owned()).collect();
    old.extend((0..PROMPT_ROWS).map(|i| format!("line {i}")));
    old.push(HINT.to_owned());
    assert_eq!(top(&old), None);
}

#[test]
fn neg_there_is_no_top_on_an_empty_or_blank_screen() {
    assert_eq!(top::<&str>(&[]), None);
    assert_eq!(top(&["", ""]), None);
}

// M17, the `promptTopRow` half of the case on the tail row of a wrapped footer.

#[test]
fn neg_the_tail_of_a_wrapped_footer_gives_no_prompt_and_no_top() {
    let wrap80: &[&str] = &[
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} n to add notes \u{b7} Tab to switch questions \u{b7}",
        "Esc to cancel",
    ];
    let wrap52: &[&str] = &[
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} n to add notes \u{b7}",
        "Tab to switch questions \u{b7} Esc to cancel",
    ];
    let above: &[&str] = &[
        "transcript line",
        "Pick a shape",
        "",
        "  Chat about this",
        "",
    ];
    let options: &[&str] = &["Do you want to proceed?", "\u{276f} 1. Yes", "  2. No", ""];
    for rows in [
        [above, wrap80].concat(),
        [above, wrap52].concat(),
        [options, wrap80].concat(),
    ] {
        assert_eq!(top(&rows), None, "{rows:?}");
    }
}
