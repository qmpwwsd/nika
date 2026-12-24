//! `surveyOf (+): the rating question` of `test/survey.test.js`.

use super::support::{O, Q, Shot, ready, strings};
use crate::draft::{draft, squashed};
use crate::survey::{SURVEY_OPTIONS, Survey, SurveyStop, survey};
use crate::text::sig16;

#[test]
fn pos_two_exact_rows_above_an_empty_box_are_ready_with_four_options_and_a_sig() {
    let (sig, _) = ready(&Shot::default());
    assert_eq!(sig.len(), 16);
    assert!(
        sig.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    assert_eq!(
        SURVEY_OPTIONS,
        [(1, "Bad"), (2, "Fine"), (3, "Good"), (0, "Dismiss")]
    );
}

#[test]
fn pos_top_is_the_screen_row_of_the_question() {
    for above in [
        &[""][..],
        &["Done. Anything else?", ""],
        &["a", "b", "c", "d", "e"],
        &["a", "", "", "b", "", ""],
    ] {
        let shot = Shot::above(above);
        let (_, top) = ready(&shot);
        assert_eq!(top, above.len());
        assert_eq!(shot.screen().rows[top].text(), Q);
    }
    let shot = Shot {
        cols: 60,
        free: strings(&["                    \u{25d0} medium \u{b7} /effort"]),
        ..Shot::default()
    };
    assert_eq!(ready(&shot).1, 2);
}

#[test]
fn neg_top_is_not_in_the_sig() {
    let (sig_a, top_a) = ready(&Shot::above(&["same line", ""]));
    let (sig_b, top_b) = ready(&Shot::above(&["same line", "", ""]));
    assert_eq!(sig_a, sig_b);
    assert_ne!(top_a, top_b);
}

#[test]
fn neg_a_terminal_only_survey_and_no_survey_carry_no_top() {
    let stop = |shot: &Shot, vim| survey(&shot.screen(), vim);
    let terminal = |reason| Some(Survey::Terminal(reason));
    let consent = Shot {
        between: strings(&["\u{25cf} Can Anthropic look at your session transcript?"]),
        ..Shot::default()
    };
    assert_eq!(stop(&consent, false), terminal(SurveyStop::Consent));
    let bypass = Shot {
        footer: Some("\u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle)".to_owned()),
        ..Shot::default()
    };
    assert_eq!(stop(&bypass, false), terminal(SurveyStop::Bypass));
    assert_eq!(
        stop(&Shot::typed(&["hello"]), false),
        terminal(SurveyStop::Input)
    );
    assert_eq!(stop(&Shot::default(), true), terminal(SurveyStop::Normal));
    let none = Shot {
        q: None,
        opt: None,
        ..Shot::default()
    };
    assert_eq!(stop(&none, false), None);
}

#[test]
fn pos_the_sig_is_sha256_over_question_options_and_three_non_blank_rows_above() {
    let shot = Shot::above(&["line one", "line two", "", "line three", "line four", ""]);
    let want = format!(
        "[\"{Q}\",\"{}\",[\"line two\",\"line three\",\"line four\"]]",
        O.trim()
    );
    assert_eq!(ready(&shot).0, sig16(want.as_bytes()));
    let want = format!("[\"{Q}\",\"{}\",[]]", O.trim());
    assert_eq!(ready(&Shot::above(&[""])).0, sig16(want.as_bytes()));
}

#[test]
fn pos_a_placeholder_a_suggestion_and_no_ghost_text_all_read() {
    for ghost in [Some(super::support::GHOST), Some("run the tests"), None] {
        let shot = Shot {
            ghost: ghost.map(str::to_owned),
            ..Shot::default()
        };
        ready(&shot);
    }
}

#[test]
fn pos_the_row_between_the_options_and_the_box_can_hold_anything() {
    for free in [
        "",
        "                                              \u{25d0} medium \u{b7} /effort",
        "You've used 80% of your weekly limit \u{b7} resets Mon",
        "tmux focus-events off \u{b7} add 'set -g focus-events on' to your tmux.conf",
    ] {
        let shot = Shot {
            free: strings(&[free]),
            ..Shot::default()
        };
        ready(&shot);
    }
}

#[test]
fn pos_the_sig_of_quotes_a_backslash_and_other_scripts_is_that_of_0x() {
    let shot = Shot::above(&[
        "Done: \"quoted\" text",
        "path C:\\tmp\\a \\ b",
        "caf\u{e9} \u{65e5}\u{672c} \u{2192} ok",
        "",
    ]);
    // Computed with `surveyOf` of `src/survey.js`.
    assert_eq!(ready(&shot).0, "90f412c158781def");
}

#[test]
fn pos_a_box_in_vim_insert_and_a_plain_box_read() {
    // `vim_normal` is the caller's memory of INSERT with no mark now: false for both.
    let insert = Shot {
        insert: true,
        ..Shot::default()
    };
    ready(&insert);
    ready(&Shot::default());
}

#[test]
fn pos_a_named_session_a_wide_pane_and_46_columns_read() {
    let named = Shot {
        label: Some("release-notes".to_owned()),
        ..Shot::default()
    };
    ready(&named);
    for cols in [200, 46] {
        ready(&Shot {
            cols,
            ..Shot::default()
        });
    }
}

#[test]
fn pos_no_break_and_trailing_spaces_are_ignored() {
    let nb = |text: &str| Some(text.replace(' ', "\u{a0}"));
    ready(&Shot {
        q: nb(Q),
        opt: nb(O),
        ..Shot::default()
    });
    ready(&Shot {
        q: Some(format!("{Q}      ")),
        opt: Some(format!("{O}                ")),
        ..Shot::default()
    });
}

/// The survey rows `q` and `opt` with each space a no-break space: no box to type into.
fn assert_no_box_with_no_break_spaces(q: &str, opt: Option<&str>) {
    let nb = |text: &str| text.replace(' ', "\u{a0}");
    let shot = Shot {
        q: Some(nb(q)),
        opt: opt.map(nb),
        ..Shot::default()
    };
    assert_eq!(draft(&shot.screen()), None);
    assert_eq!(squashed(&shot.screen()), None);
}

#[test]
fn neg_a_survey_with_no_break_spaces_leaves_no_box_to_type_into() {
    assert_no_box_with_no_break_spaces(Q, Some(O));
}

#[test]
fn neg_the_transcript_question_with_no_break_spaces_leaves_no_box_to_type_into() {
    let question = "\u{25cf} Can Anthropic look at your session transcript?";
    assert_no_box_with_no_break_spaces(question, None);
}

#[test]
fn neg_the_row_after_a_rating_with_no_break_spaces_leaves_no_box_to_type_into() {
    let after = "(Optional) Press [1] to tell us more \u{b7} /feedback";
    assert_no_box_with_no_break_spaces(after, None);
}

#[test]
fn pos_the_sig_changes_with_the_rows_above_and_not_below() {
    let sig = |shot: &Shot| ready(shot).0;
    let a = sig(&Shot::default());
    let below = [
        Shot {
            footer: Some(
                "\u{23f5}\u{23f5} auto mode on (shift+tab to cycle) \u{b7} \u{2190} for agents"
                    .to_owned(),
            ),
            ..Shot::default()
        },
        Shot {
            ghost: Some("another suggestion".to_owned()),
            ..Shot::default()
        },
        Shot {
            free: strings(&["You've used 90% of your weekly limit"]),
            ..Shot::default()
        },
    ];
    for shot in &below {
        assert_eq!(sig(shot), a);
    }
    assert_ne!(sig(&Shot::above(&["Done. Anything else?!", ""])), a);
    assert_ne!(
        sig(&Shot::above(&["a", "b", "c", ""])),
        sig(&Shot::above(&["a", "b", "changed", ""])),
        "the third row above counts"
    );
    assert_eq!(
        sig(&Shot::above(&["older", "x", "y", "z", ""])),
        sig(&Shot::above(&["older changed", "x", "y", "z", ""])),
        "a fourth non-blank row above does not"
    );
}
