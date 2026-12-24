//! Port map row G2: a question step.

use super::fixtures::{
    Ask, BUTTON, Mark, ask, checks, opt, q, q_at, question_rows, row_at, step, strings,
};
use crate::dialog::{Body, Button, Choice, Focus, Question, Tab, TextRow};
use crate::fixture::{row, spans};
use crate::screen::{Color, Style};

fn choice(n: u8, label: &str, description: Option<&str>) -> Choice {
    Choice {
        n,
        label: label.to_owned(),
        description: description.map(str::to_owned),
        checked: false,
    }
}

fn tab(header: &str, answered: bool) -> Tab {
    Tab {
        header: header.to_owned(),
        answered,
    }
}

fn four_tabs() -> Vec<String> {
    strings(&["Tools", "Project", "Name", "Mode"])
}

#[test]
fn pos_a_single_question_reads_whole() {
    let single = Ask {
        tabs: strings(&["Color"]),
        question: question_rows(&["Which color?"]),
        options: vec![opt("Red", &["Warm"]), opt("Blue", &[])],
        ..ask()
    };
    let step = step(single.rows());
    let read = super::fixtures::question_of(&step);
    assert_eq!(read.current, 0);
    assert_eq!(
        read.options,
        [choice(1, "Red", Some("Warm")), choice(2, "Blue", None)]
    );
    assert_eq!(read.text_row.as_ref().map(|t| t.n), Some(3));
    assert_eq!(read.chat, Some(4));
    assert_eq!(step.focus, Some(Focus::Option(1)));
}

#[test]
fn pos_a_two_tab_single_select_question_with_descriptions_reads_whole() {
    let step = step(ask().rows());
    assert_eq!(
        step.body,
        Body::Question(Question {
            tabs: vec![tab("Project", false), tab("Tools", false)],
            current: 0,
            question: "Which project should I open?".to_owned(),
            multi: false,
            options: vec![
                choice(1, "acme-api", Some("Open the acme-api project.")),
                choice(2, "web-shop", Some("Open the web-shop project.")),
                choice(3, "demo-api", Some("Open the demo-api project.")),
            ],
            text_row: Some(TextRow {
                n: 4,
                value: None,
                checked: false
            }),
            chat: Some(5),
            button: None,
            preview: None,
        })
    );
    assert_eq!(step.focus, Some(Focus::Option(1)));
    assert_eq!((step.insert, step.bypass, step.top), (false, false, 2));
    assert_eq!(step.sig.len(), 16);
    assert!(step.sig.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn pos_a_one_question_single_dialog_has_one_tab_and_no_submit() {
    let read = q(Ask {
        tabs: strings(&["Project"]),
        ..ask()
    }
    .rows());
    assert!(read.single());
    assert_eq!((read.tabs.len(), read.multi, read.current), (1, false, 0));
}

#[test]
fn pos_the_current_tab_is_read_from_the_mark_at_every_position() {
    let tabs = strings(&["Tools", "Project", "Name", "Mode"]);
    for mark in [Mark::Bg, Mark::Reverse, Mark::Both] {
        for i in 0..tabs.len() {
            let answered = if i > 0 { vec![0] } else { Vec::new() };
            let read = q(Ask {
                tabs: tabs.clone(),
                current: vec![i],
                mark,
                answered,
                ..ask()
            }
            .rows());
            assert_eq!(read.current, i);
            let marks: Vec<bool> = read.tabs.iter().map(|t| t.answered).collect();
            let want: Vec<bool> = (0..tabs.len()).map(|n| n == 0 && i > 0).collect();
            assert_eq!(marks, want);
        }
    }
}

#[test]
fn pos_a_tab_with_a_black_background_counts_as_marked() {
    let mut rows = ask().rows();
    let strip = row_at(&rows, "Project  ");
    let black = Style {
        bg: Color::Index(0),
        ..Style::default()
    };
    rows[strip] = spans(&[
        ("\u{2190} ", Style::default()),
        (" \u{2610} Project ", black),
        (
            "  \u{2610} Tools   \u{2714} Submit  \u{2192}",
            Style::default(),
        ),
    ]);
    assert_eq!(q(rows).current, 0);
}

#[test]
fn pos_a_multi_select_question_has_boxes_and_a_next_button() {
    let multi = Ask {
        tabs: four_tabs(),
        multi: true,
        options: checks(),
        question: question_rows(&["Which checks should I run?"]),
        ..ask()
    };
    let step = step(multi.rows());
    let read = super::fixtures::question_of(&step);
    assert!(read.multi);
    assert_eq!(
        read.options,
        [
            choice(1, "lint", Some("Run the linter.")),
            choice(2, "test", Some("Run the tests.")),
            choice(3, "build", Some("Build the project.")),
        ]
    );
    assert_eq!(
        read.text_row,
        Some(TextRow {
            n: 4,
            value: None,
            checked: false
        })
    );
    assert_eq!((read.button, read.chat), (Some(Button::Next), Some(5)));
    assert_eq!(step.focus, Some(Focus::Option(1)));
}

#[test]
fn pos_checked_boxes_an_answered_tab_and_the_focused_button() {
    let multi = Ask {
        current: vec![1],
        answered: vec![1],
        multi: true,
        options: checks(),
        checks: vec![1, 3],
        focus: BUTTON,
        button: "Submit",
        ..ask()
    };
    let step = step(multi.rows());
    let read = super::fixtures::question_of(&step);
    let checked: Vec<bool> = read.options.iter().map(|o| o.checked).collect();
    assert_eq!(checked, [true, false, true]);
    assert!(read.tabs[1].answered);
    assert_eq!(read.button, Some(Button::Submit));
    assert_eq!((step.focus, step.insert), (Some(Focus::Button), false));
}

#[test]
fn pos_the_last_multi_tab_shows_submit_and_a_one_question_multi_is_single() {
    let base = Ask {
        multi: true,
        options: checks(),
        button: "Submit",
        ..ask()
    };
    let last = q(Ask {
        current: vec![1],
        ..base.clone()
    }
    .rows());
    assert_eq!(last.button, Some(Button::Submit));
    let one = Ask {
        tabs: strings(&["Tools"]),
        ..base
    };
    assert_eq!(q(one.rows()).button, Some(Button::Submit));
    assert!(
        q(Ask {
            nav: Some("\u{2191}/\u{2193}"),
            ..one
        }
        .rows())
        .single()
    );
}

#[test]
fn pos_the_focused_text_row_in_vim_insert_has_no_value() {
    let step = step(
        Ask {
            focus: 4,
            insert: true,
            ..ask()
        }
        .rows(),
    );
    let read = super::fixtures::question_of(&step);
    assert_eq!(step.focus, Some(Focus::Option(4)));
    assert!(step.insert);
    assert_eq!(
        read.text_row,
        Some(TextRow {
            n: 4,
            value: None,
            checked: false
        })
    );
}

#[test]
fn pos_300_typed_characters_wrap_onto_indented_rows_and_join_with_one_space() {
    let words: Vec<String> = (1..=60).map(|i| format!("w{i:03}")).collect();
    let typed = format!("{}x", words.join(" "));
    assert_eq!(typed.len(), 300);
    let lines = vec![
        typed[..114].to_owned(),
        typed[115..224].to_owned(),
        typed[225..].to_owned(),
    ];
    assert_eq!(lines.join(" "), typed);
    let step = step(
        Ask {
            focus: 4,
            insert: true,
            text: Some(lines),
            ..ask()
        }
        .rows(),
    );
    let read = super::fixtures::question_of(&step);
    assert_eq!(
        read.text_row.as_ref().and_then(|t| t.value.clone()),
        Some(typed)
    );
    assert_eq!(step.focus, Some(Focus::Option(4)));
}

#[test]
fn pos_vim_normal_keeps_the_typed_text_and_no_insert() {
    let typed = Some(strings(&["my custom proj"]));
    let step = step(
        Ask {
            focus: 4,
            text: typed,
            ..ask()
        }
        .rows(),
    );
    assert!(!step.insert);
    let value = super::fixtures::question_of(&step)
        .text_row
        .as_ref()
        .and_then(|t| t.value.clone());
    assert_eq!(value.as_deref(), Some("my custom proj"));
}

#[test]
fn pos_a_multi_text_row_with_typed_text_is_checked() {
    let multi = Ask {
        current: vec![1],
        multi: true,
        options: checks(),
        checks: vec![1],
        focus: 4,
        text: Some(strings(&["my custom check"])),
        button: "Submit",
        ..ask()
    };
    let want = TextRow {
        n: 4,
        value: Some("my custom check".to_owned()),
        checked: true,
    };
    assert_eq!(q(multi.rows()).text_row, Some(want));
}

#[test]
fn pos_an_answered_tick_leaves_the_label_of_an_option_and_of_the_text_row() {
    let read = q(Ask {
        ticks: vec![2],
        ..ask()
    }
    .rows());
    assert_eq!(read.options[1].label, "web-shop");
    let ticked: Vec<bool> = read.options.iter().map(|o| o.checked).collect();
    assert_eq!(ticked, [false, true, false]);
    let text = Ask {
        ticks: vec![4],
        text: Some(strings(&["gamma-x"])),
        ..ask()
    };
    let mut rows = text.rows();
    let at_row = row_at(&rows, "  4.");
    rows[at_row] = row("  4. gamma-x \u{2714}");
    let want = TextRow {
        n: 4,
        value: Some("gamma-x".to_owned()),
        checked: true,
    };
    assert_eq!(q(rows).text_row, Some(want));
}

#[test]
fn pos_a_wrapped_description_joins_with_one_space_at_indent_5_and_9() {
    let wrapped = vec![
        opt(
            "acme-api",
            &[
                "Open the acme-api project, including the",
                "shared libraries.",
            ],
        ),
        opt("web-shop", &["x"]),
    ];
    let read = q(Ask {
        options: wrapped,
        ..ask()
    }
    .rows());
    assert_eq!(
        read.options[0].description.as_deref(),
        Some("Open the acme-api project, including the shared libraries.")
    );
    let multi = vec![
        opt("lint", &["Run the linter and", "fix."]),
        opt("test", &[]),
    ];
    let read = q(Ask {
        multi: true,
        options: multi,
        ..ask()
    }
    .rows());
    assert_eq!(
        read.options[0].description.as_deref(),
        Some("Run the linter and fix.")
    );
    assert_eq!(read.options[1].description, None);
}

#[test]
fn pos_a_wrapped_question_joins_and_a_fitting_first_word_is_a_description() {
    let two = question_rows(&[
        "Which project should I open for the",
        "weekly release review today?",
    ]);
    let read = q(Ask {
        question: two,
        ..ask()
    }
    .rows());
    assert_eq!(
        read.question,
        "Which project should I open for the weekly release review today?"
    );
    let row64 = "x".repeat(59);
    let options = vec![opt(&row64, &["Open the project."]), opt("web-shop", &["y"])];
    let read = q_at(
        Ask {
            cols: 70,
            options,
            ..ask()
        }
        .rows(),
        70,
    );
    assert_eq!(read.options[0].label, row64);
    assert_eq!(
        read.options[0].description.as_deref(),
        Some("Open the project.")
    );
}
