//! Port map rows G1, G6 and G7: the identity of a step, its `sig`, and `other_allowed`.

use super::fixtures::{
    Ask, BUTTON, ask, checks, opt, opts, padded, q, step, step_at, strings, trailing, with_agents,
};
use crate::dialog::{Body, Choice, Question, Step, Tab, identity};
use crate::text::sig16;

#[expect(clippy::needless_pass_by_value, reason = "a throwaway screen per call")]
fn sig(a: Ask) -> String {
    step(a.rows()).sig
}

fn multi_ask() -> Ask {
    Ask {
        tabs: strings(&["Tools", "Project"]),
        multi: true,
        options: checks(),
        ..ask()
    }
}

/// A step built by hand, for the bytes under the `sig`.
fn built(header: &str, question: &str, multi: bool, options: &[(&str, Option<&str>)]) -> Step {
    let options = options
        .iter()
        .zip(1..)
        .map(|(&(label, description), n)| Choice {
            n,
            label: label.to_owned(),
            description: description.map(str::to_owned),
            checked: false,
        })
        .collect();
    Step {
        sig: String::new(),
        bypass: false,
        top: 0,
        insert: false,
        focus: None,
        body: Body::Question(Question {
            tabs: vec![Tab {
                header: header.to_owned(),
                answered: false,
            }],
            current: 0,
            question: question.to_owned(),
            multi,
            options,
            text_row: None,
            chat: None,
            button: None,
            preview: None,
        }),
    }
}

#[test]
fn pos_the_constants_hold_the_design_values() {
    use crate::dialog::{
        ANSWER_MAX, DESC_MAX, HEADER_MAX, LABEL_MAX, MULTI_OTHER, NUMBER_MAX, QUESTION_MAX, Reason,
        TABS_MAX,
    };
    const { assert!(MULTI_OTHER) };
    assert_eq!(
        [TABS_MAX, HEADER_MAX, QUESTION_MAX, LABEL_MAX],
        [8, 40, 500, 200]
    );
    assert_eq!((NUMBER_MAX, DESC_MAX, ANSWER_MAX), (9, 500, 500));
    let order = [
        Reason::Cut,
        Reason::Clipped,
        Reason::Wide,
        Reason::Numbers,
        Reason::Tab,
        Reason::Layout,
        Reason::Survey,
    ];
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn pos_the_sig_is_over_the_documented_bytes() {
    let bytes =
        br#"["ask",["question",["Color"],0,"Which color?",false,[["Red","Warm"],["Blue",null]]]]"#;
    assert_eq!(sig16(bytes), "aa6868fd788a30e8");
    let step = built(
        "Color",
        "Which color?",
        false,
        &[("Red", Some("Warm")), ("Blue", None)],
    );
    assert_eq!(
        identity(&step).map(String::into_bytes),
        Some(bytes.to_vec())
    );
}

#[test]
fn pos_wide_quoted_and_control_characters_are_written_as_json_stringify_writes_them() {
    let step = built(
        "C\u{f6}l",
        "\u{65e5}\u{672c} \"x\" \\ \u{7}\t\u{2028}\u{1f600}",
        true,
        &[("a/b", Some("<&>")), ("\u{7f}", None)],
    );
    let want = "[\"ask\",[\"question\",[\"C\u{f6}l\"],0,\
                \"\u{65e5}\u{672c} \\\"x\\\" \\\\ \\u0007\\t\u{2028}\u{1f600}\",true,\
                [[\"a/b\",\"<&>\"],[\"\u{7f}\",null]]]]";
    assert_eq!(identity(&step).as_deref(), Some(want));
    assert_eq!(sig16(want.as_bytes()), "64f3ad461095bebe");
}

#[test]
fn pos_the_sig_of_a_read_step_is_the_one_0x_gave() {
    assert_eq!(sig(ask()), "5a9df54a8c7b5ef8");
    assert_eq!(sig(multi_ask()), "4bb596a5a352e885");
    assert_eq!(
        sig(Ask {
            tabs: strings(&["Project"]),
            ..ask()
        }),
        "08f7eb2dfe99fee2"
    );
}

#[test]
fn neg_moving_the_focus_or_a_check_does_not_change_the_sig() {
    let base = sig(ask());
    let typed = Some(strings(&["my custom proj"]));
    assert_eq!(sig(Ask { focus: 2, ..ask() }), base);
    assert_eq!(
        sig(Ask {
            focus: 4,
            insert: true,
            ..ask()
        }),
        base
    );
    assert_eq!(
        sig(Ask {
            focus: 4,
            text: typed,
            ..ask()
        }),
        base
    );
    assert_eq!(
        sig(Ask {
            ticks: vec![2],
            answered: vec![0],
            ..ask()
        }),
        base
    );
    assert_eq!(sig(Ask { focus: 5, ..ask() }), base);
    let multi = sig(multi_ask());
    assert_eq!(
        sig(Ask {
            checks: vec![1, 2],
            ..multi_ask()
        }),
        multi
    );
    assert_eq!(
        sig(Ask {
            focus: 4,
            text: Some(strings(&["x"])),
            ..multi_ask()
        }),
        multi
    );
    assert_eq!(
        sig(Ask {
            focus: BUTTON,
            ..multi_ask()
        }),
        multi
    );
}

#[test]
fn pos_the_sig_changes_with_every_part_of_the_step() {
    let with_first = |label: &str, desc: &str| {
        let mut options = opts();
        options[0] = opt(label, &[desc]);
        Ask { options, ..ask() }
    };
    let changed = [
        Ask {
            current: vec![1],
            ..ask()
        },
        Ask {
            question: super::fixtures::question_rows(&["Which project should I close?"]),
            ..ask()
        },
        with_first("acme-api2", "Open the acme-api project."),
        with_first("acme-api", "Open it."),
        Ask {
            tabs: strings(&["Project", "Other"]),
            ..ask()
        },
        Ask {
            options: opts()[..2].to_vec(),
            ..ask()
        },
        Ask {
            multi: true,
            ..ask()
        },
    ];
    assert!(
        q(Ask {
            multi: true,
            ..ask()
        }
        .rows())
        .multi
    );
    let mut seen = vec![sig(ask())];
    for a in changed {
        let next = sig(a);
        assert!(!seen.contains(&next), "{}", seen.len());
        seen.push(next);
    }
}

#[test]
fn neg_the_sig_does_not_depend_on_height_padding_the_agent_list_or_no_break_spaces() {
    let base = sig(ask());
    let mut above = super::fixtures::texts_rows(&["\u{23fa} older text"; 30]);
    above.push(crate::fixture::row(""));
    assert_eq!(sig(Ask { above, ..ask() }), base);
    assert_eq!(step(trailing(padded(ask().rows(), 120), 4)).sig, base);
    assert_eq!(step(with_agents(ask().rows(), 3)).sig, base);
    let nbsp = Ask {
        question: super::fixtures::question_rows(&["Which\u{a0}project\u{a0}should I open?"]),
        options: vec![
            opt("acme-api", &["Open\u{a0}the acme-api project."]),
            opts()[1].clone(),
            opts()[2].clone(),
        ],
        ..ask()
    };
    assert_eq!(step_at(nbsp.rows(), 120).sig, base);
}

#[test]
fn pos_other_is_allowed_on_a_single_select_and_on_the_last_multi_tab() {
    assert!(q(ask().rows()).other_allowed());
    let last = Ask {
        current: vec![1],
        multi: true,
        options: checks(),
        button: "Submit",
        ..ask()
    };
    assert!(q(last.rows()).other_allowed());
    let one = Ask {
        tabs: strings(&["Tools"]),
        multi: true,
        options: checks(),
        button: "Submit",
        ..ask()
    };
    assert!(q(one.rows()).other_allowed());
}

#[test]
fn neg_other_is_not_allowed_on_a_multi_tab_that_is_not_the_last() {
    assert!(!q(multi_ask().rows()).other_allowed());
}
