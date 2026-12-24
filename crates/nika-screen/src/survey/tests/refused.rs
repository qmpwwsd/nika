//! `surveyOf (\u{2212})` of `test/survey.test.js`.

use super::support::{ASK_FOOTER, O, PROMPT, Q, Shot, prompt_screen, strings, text_screen};
use crate::survey::{Survey, SurveyStop, survey};

const CONSENT: &str =
    "Can Anthropic look at your session transcript to help us improve Claude Code?";

fn stop(shot: &Shot, vim: bool) -> Option<SurveyStop> {
    match survey(&shot.screen(), vim) {
        None => None,
        Some(Survey::Terminal(reason)) => Some(reason),
        Some(Survey::Ready { .. }) => panic!("ready"),
    }
}

fn reason(shot: &Shot) -> Option<SurveyStop> {
    stop(shot, false)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "it fills the optional rows of a Shot"
)]
fn q(text: &str) -> Option<String> {
    Some(text.to_owned())
}

const UNREADABLE: Option<SurveyStop> = Some(SurveyStop::Unreadable);
const INPUT: Option<SurveyStop> = Some(SurveyStop::Input);

#[test]
fn neg_no_survey_on_screen_is_none() {
    let quoted = Shot {
        q: q("Claude asked: How is Claude doing this session? (optional)"),
        opt: q("it listed 1: Bad 2: Fine 3: Good 0: Dismiss (quoted)"),
        ..Shot::default()
    };
    assert_eq!(reason(&quoted), None);
    let plain = Shot {
        q: None,
        opt: None,
        ..Shot::typed(&["hello"])
    };
    assert_eq!(reason(&plain), None);
    assert_eq!(survey(&text_screen(&[]), false), None);
}

#[test]
fn neg_the_rows_after_a_rating_are_no_survey() {
    let row = "(Optional) Press [1] to tell us more \u{b7} /feedback";
    let shot = |q_row: Option<String>| Shot {
        q: q_row,
        opt: q(row),
        ..Shot::default()
    };
    let thanks = q("Thanks for the feedback!");
    assert_eq!(reason(&shot(thanks.clone())), None);
    assert_eq!(reason(&shot(None)), None);
    assert_eq!(
        reason(&Shot {
            lines: strings(&["1"]),
            ..shot(thanks.clone())
        }),
        None
    );
    assert_eq!(
        reason(&Shot {
            insert: true,
            ..shot(thanks.clone())
        }),
        None
    );
    assert_eq!(
        reason(&Shot {
            free: strings(&["tmux focus-events off"]),
            ..shot(thanks)
        }),
        None
    );
}

#[test]
fn neg_a_permission_prompt_or_a_dialog_owns_the_slot() {
    let prompt = prompt_screen(&[&[Q, O], PROMPT].concat());
    assert_eq!(survey(&prompt, false), None);
    let quoted = prompt_screen(&[PROMPT, &[Q, O]].concat());
    assert!(!matches!(
        survey(&quoted, false),
        Some(Survey::Ready { .. })
    ));
    let dialog = prompt_screen(&[
        Q,
        O,
        "",
        "Which project?",
        " \u{276f} 1. acme-api",
        "   2. web-shop",
        ASK_FOOTER,
    ]);
    assert_eq!(survey(&dialog, false), None);
}

#[test]
fn neg_the_transcript_question_is_consent() {
    let consent = Some(SurveyStop::Consent);
    let bullet = format!("\u{25cf} {CONSENT}");
    for text in [bullet.clone(), format!("  {bullet}"), CONSENT.to_owned()] {
        let shot = Shot {
            q: Some(text.clone()),
            opt: q("  y: Yes    n: No     d: Don't ask again"),
            ..Shot::default()
        };
        assert_eq!(reason(&shot), consent, "{text}");
    }
    let beside = Shot {
        between: vec![bullet.clone()],
        ..Shot::default()
    };
    assert_eq!(reason(&beside), consent);
    assert_eq!(reason(&Shot::above(&[&bullet, ""])), consent);
}

#[test]
fn neg_bypass_in_the_last_rows_is_bypass() {
    let bypass = Some(SurveyStop::Bypass);
    let footer = Shot {
        footer: q("\u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle)"),
        ..Shot::default()
    };
    assert_eq!(reason(&footer), bypass);
    let between = Shot {
        free: strings(&["bypass was mentioned here"]),
        ..Shot::default()
    };
    assert_eq!(reason(&between), bypass);
    assert_eq!(
        reason(&Shot::above(&["we discussed the BYPASS flag", ""])),
        bypass
    );
    assert_eq!(
        reason(&Shot::above(&["by\u{200b}pass", ""])),
        bypass,
        "invisible characters do not hide it"
    );
    let far: Vec<String> = (0..20).map(|i| format!("row {i}")).collect();
    let mut above = vec!["a bypass long ago"];
    above.extend(far.iter().map(String::as_str));
    above.push("");
    assert!(matches!(
        survey(&Shot::above(&above).screen(), false),
        Some(Survey::Ready { .. })
    ));
}

#[test]
fn neg_one_row_only_or_a_gap_between_them_is_unreadable() {
    let no_opt = Shot {
        opt: None,
        ..Shot::default()
    };
    let no_q = Shot {
        q: None,
        ..Shot::default()
    };
    let between = |text: &str| Shot {
        between: strings(&[text]),
        ..Shot::default()
    };
    for shot in [no_opt, no_q, between(""), between("some notice")] {
        assert_eq!(reason(&shot), UNREADABLE);
    }
}

#[test]
fn neg_two_question_rows_or_two_options_rows_are_unreadable() {
    assert_eq!(reason(&Shot::above(&[Q, O, ""])), UNREADABLE);
    let second = Shot {
        free: strings(&[O]),
        ..Shot::default()
    };
    assert_eq!(reason(&second), UNREADABLE);
    assert_eq!(reason(&Shot::above(&[Q, ""])), UNREADABLE);
}

#[test]
fn neg_the_other_survey_questions_and_options_rows_are_unreadable() {
    let long = "\u{25cf} How well is Claude following the instructions you gave earlier in this conversation? (optional)";
    let asked = |text: &str| Shot {
        q: q(text),
        ..Shot::default()
    };
    let options = |text: &str| Shot {
        opt: q(text),
        ..Shot::default()
    };
    let unsure = "  1: Bad    2: Fine   3: Good   4: Unsure 0: Dismiss";
    let memory = Shot {
        q: q("\u{25cf} How was Claude's recollection? (optional)"),
        ..options(unsure)
    };
    for shot in [
        asked(long),
        memory,
        options(unsure),
        options("  1: Bad    2: Fine   3: Good"),
    ] {
        assert_eq!(reason(&shot), UNREADABLE);
    }
}

#[test]
fn neg_the_indents_of_the_capture_are_exact() {
    for lead in [" ", "  "] {
        let shot = Shot {
            q: Some(format!("{lead}{Q}")),
            ..Shot::default()
        };
        assert_eq!(reason(&shot), UNREADABLE, "bullet at {}", lead.len());
    }
    for lead in ["", " ", "    "] {
        let shot = Shot {
            opt: Some(format!("{lead}{}", O.trim())),
            ..Shot::default()
        };
        assert_eq!(reason(&shot), UNREADABLE, "options at {}", lead.len());
    }
}

#[test]
fn neg_the_question_without_its_bullet_or_with_another_is_not_the_rating_row() {
    for text in [
        "How is Claude doing this session? (optional)",
        "\u{23fa} How is Claude doing this session? (optional)",
    ] {
        let shot = Shot {
            q: q(text),
            ..Shot::default()
        };
        assert_eq!(reason(&shot), UNREADABLE, "{text}");
    }
}

#[test]
fn neg_a_narrow_pane_that_wraps_the_question_or_splits_the_options_is_unreadable() {
    let question = q("\u{25cf} How is Claude doing this session?");
    let wrapped = |cols| Shot {
        cols,
        q: question.clone(),
        between: strings(&["  (optional)"]),
        ..Shot::default()
    };
    assert_eq!(reason(&wrapped(44)), UNREADABLE);
    let split = Shot {
        opt: q("  1: Bad  2: Fine  3: Good  0:"),
        free: strings(&["  Dismiss"]),
        ..wrapped(40)
    };
    assert_eq!(reason(&split), UNREADABLE);
}

#[test]
fn neg_the_rows_must_sit_directly_above_the_box() {
    for free in [&[][..], &["", ""], &["", "notice", ""]] {
        let shot = Shot {
            free: strings(free),
            ..Shot::default()
        };
        assert_eq!(reason(&shot), UNREADABLE, "{free:?}");
    }
    let outside = Shot {
        q: None,
        opt: None,
        ..Shot::above(&["x", ""])
    };
    let below = Shot {
        below: strings(&[Q, O]),
        ..outside.clone()
    };
    assert_eq!(reason(&below), UNREADABLE, "the pair under the box");
    let inside = Shot {
        lines: vec![Q.to_owned(), format!("  {}", O.trim())],
        ghost: None,
        ..outside
    };
    assert_eq!(reason(&inside), UNREADABLE, "the pair typed inside the box");
}

#[test]
fn neg_no_box_or_fewer_than_two_rules_is_unreadable() {
    let mut cut = Shot::default().screen();
    cut.rows.truncate(3);
    assert_eq!(
        survey(&cut, false),
        Some(Survey::Terminal(SurveyStop::Unreadable))
    );
    assert_eq!(
        survey(&text_screen(&["Done. Anything else?", "", Q, O]), false),
        Some(Survey::Terminal(SurveyStop::Unreadable))
    );
}

#[test]
fn neg_text_in_the_box_is_input() {
    for lines in [&["hello"][..], &["3"], &["a", "b"], &["/help"]] {
        assert_eq!(reason(&Shot::typed(lines)), INPUT, "{lines:?}");
    }
}

#[test]
fn neg_a_cursor_outside_the_box_is_input() {
    let screen = Shot::default().screen();
    let at = screen.cursor.row;
    for row in [0, at - 1, at + 1, at + 2, u16::MAX] {
        let mut moved = screen.clone();
        moved.cursor.row = row;
        assert_eq!(
            survey(&moved, false),
            Some(Survey::Terminal(SurveyStop::Input)),
            "row {row}"
        );
    }
}

#[test]
fn neg_a_bash_box_history_or_an_unknown_footer_is_input() {
    assert_eq!(
        survey(&Shot::default().bash(), false),
        Some(Survey::Terminal(SurveyStop::Input))
    );
    let history = Shot {
        label: q("History 2/9"),
        ..Shot::default()
    };
    assert_eq!(reason(&history), INPUT);
    let footer = Shot {
        footer: q("a footer nobody recognises"),
        ..Shot::default()
    };
    assert_eq!(reason(&footer), INPUT);
}

#[test]
fn neg_vim_normal_is_normal() {
    assert_eq!(stop(&Shot::default(), true), Some(SurveyStop::Normal));
    assert!(matches!(
        survey(&Shot::default().screen(), false),
        Some(Survey::Ready { .. })
    ));
}

#[test]
fn neg_the_order_of_the_verdicts() {
    let all = Shot {
        free: strings(&["bypass"]),
        ..Shot::typed(&["x"])
    };
    assert_eq!(stop(&all, true), Some(SurveyStop::Bypass));
    let no_opt = Shot {
        opt: None,
        ..Shot::typed(&["x"])
    };
    assert_eq!(stop(&no_opt, true), Some(SurveyStop::Unreadable));
    assert_eq!(stop(&Shot::typed(&["x"]), true), Some(SurveyStop::Input));
}
