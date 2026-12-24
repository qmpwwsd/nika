//! `spinnerAbove` of `test/turn.test.js`.

use super::super::spinner_above;
use super::{SPIN, Turn};

/// Whether the spinner is found above the box of a screen with these rows above it.
fn found(above: &[&str]) -> bool {
    let turn = Turn::above(above);
    spinner_above(&turn.screen().texts(), above.len())
}

fn working(text: &str) -> bool {
    found(&["\u{23fa} Working on it", text, ""])
}

#[test]
fn pos_the_spinner_row_above_the_box() {
    for text in [
        SPIN,
        "\u{2722} Drizzling\u{2026} (14s \u{b7} \u{2193} 1.2k tokens \u{b7} esc to interrupt)",
        "\u{2736} Working\u{2026} (esc to interrupt \u{b7} ctrl+t to hide todos)",
        "* Running the tests\u{2026} (3m 4s \u{b7} \u{2191} 20.5k tokens \u{b7} esc to interrupt)",
        "\u{b7} Pondering\u{2026} (1s \u{b7} esc to interrupt)",
        " \u{273b} Thinking\u{2026} (12s \u{b7} esc to interrupt)",
        "\u{273b}\u{a0}Thinking\u{2026}\u{a0}(12s\u{a0}\u{b7}\u{a0}esc\u{a0}to\u{a0}interrupt)",
    ] {
        assert!(working(text), "{text}");
    }
}

#[test]
fn pos_a_present_tense_spinner_without_the_hint_counts() {
    for text in [
        "\u{273b} Kneading\u{2026} (35m 42s \u{b7} \u{2193} 103.3k tokens)",
        "\u{2733} Imagining\u{2026} (11m 41s \u{b7} thinking with xhigh effort)",
        "\u{273b} Thinking\u{2026} (12s)",
        "\u{273b} Thinking\u{2026} (12s \u{b7} \u{2193} 1.2k tokens)",
        "\u{273b} Thinking\u{2026} (12s \u{b7} press esc to interrupt now)",
        "\u{b7} Pondering\u{2026} (1s)",
        "\u{2722} Drizzling\u{2026} (14s \u{b7} \u{2193} 1.2k tokens)",
        "\u{2736} Working\u{2026} (3s)",
        "* Running the tests\u{2026} (3m 4s \u{b7} \u{2191} 20.5k tokens)",
        "\u{273d} Brewing\u{2026} (9s)",
        " \u{273b} Thinking\u{2026} (12s)",
        "\u{273b}\u{a0}Kneading\u{2026}\u{a0}(35m\u{a0}42s\u{a0}\u{b7}\u{a0}\u{2193}\u{a0}103.3k\u{a0}tokens)",
    ] {
        assert!(working(text), "{text}");
    }
}

#[test]
fn pos_a_task_list_a_queued_message_and_a_tip_can_sit_between() {
    assert!(found(&[
        "\u{23fa} Working on it",
        SPIN,
        "  \u{23bf}  \u{25fc} Draft the outline",
        "     \u{25fb} Check the sample data",
        "\u{276f} queued earlier",
        "  ctrl+x ctrl+s to send now",
        "  Send messages to Claude while it works to steer Claude in real-time",
        "",
    ]));
    let rows: Vec<String> = (0..11).map(|i| format!("  row {i}")).collect();
    let mut above = vec![SPIN];
    above.extend(rows.iter().map(String::as_str));
    above.push("");
    assert!(found(&above), "the 12th non-blank row above the rule");
}

#[test]
fn neg_what_background_work_draws_is_not_a_spinner() {
    for text in [
        "\u{273b} Crunched for 3s \u{b7} done 4:43 PM \u{b7} 1 shell still running",
        "\u{273b} Waiting for 1 background agent to finish",
        "\u{23fa} Agent \"Sleep 100 seconds\" finished \u{b7} 43s",
        "\u{273b} Cooked for 2s",
    ] {
        assert!(!found(&["\u{23fa} Done", text, ""]), "{text}");
    }
}

#[test]
fn neg_a_hint_without_the_spinner_shape_is_not_a_spinner() {
    for text in [
        "\u{273b} Thinking (12s \u{b7} esc to interrupt)",
        "Thinking\u{2026} (12s \u{b7} esc to interrupt)",
        "\u{273b} Thinking\u{2026} (12s \u{b7} esc to interrupt) and more",
        "  Press esc to interrupt",
        "\u{23fa} The footer reads \"esc to interrupt\" while a turn runs",
        "   \u{273b} Thinking\u{2026} (12s \u{b7} esc to interrupt)",
    ] {
        assert!(!found(&[text, ""]), "{text}");
    }
}

#[test]
fn neg_the_finished_line_and_a_row_missing_a_part_are_not_a_spinner() {
    for text in [
        "\u{273b} Worked for 8m 9s \u{b7} done 4:21 PM",
        "\u{273b} Worked for 8m 9s",
        "\u{273b} Kneading (35m 42s)",
        "\u{273b} Kneading\u{2026} 35m 42s",
        "\u{273b} Kneading\u{2026}",
        "\u{273b} Kneading\u{2026} ()x",
        "\u{273b} Kneading\u{2026} (35m 42s) and more",
        "\u{273b} Kneading... (35m 42s)",
        "Kneading\u{2026} (35m 42s)",
        "   \u{273b} Kneading\u{2026} (35m 42s)",
        "\u{273b} kneading\u{2026} (35m 42s)",
        "\u{273b}  Kneading\u{2026} (35m 42s)",
    ] {
        assert!(!found(&["\u{23fa} Done", text, ""]), "{text}");
    }
}

#[test]
fn neg_other_rows_with_an_ellipsis_and_a_parenthesis_are_not_a_spinner() {
    for text in [
        "\u{23fa} Let me check the logs\u{2026} (this may take a moment)",
        "\u{25ef} general-purpose  Summarize the notes\u{2026} (12s)",
        "\u{276f} \u{23fa} demo-type  Check the links\u{2026} (3 more)",
        "  \u{25ef} main  Sort the inbox\u{2026} (idle)",
        "* sort the inbox\u{2026} (see below)",
        "- Sort the inbox\u{2026} (see below)",
        "  \u{23bf}  Reading the notes\u{2026} (2 files)",
    ] {
        assert!(!found(&[text, ""]), "{text}");
    }
}

#[test]
fn neg_a_spinner_outside_the_window_is_not_found() {
    let rows: Vec<String> = (0..12).map(|i| format!("  row {i}")).collect();
    let mut above = vec![SPIN];
    above.extend(rows.iter().map(String::as_str));
    above.push("");
    assert!(!found(&above), "13th non-blank row");
    for text in [
        SPIN,
        "\u{273b} Kneading\u{2026} (35m 42s \u{b7} \u{2193} 103.3k tokens)",
    ] {
        let below = Turn {
            below: vec![text.to_owned()],
            ..Turn::above(&[""])
        };
        assert!(!spinner_above(&below.screen().texts(), 1), "{text}");
        assert!(!below.running(), "{text}");
    }
}

#[test]
fn neg_a_top_past_the_rows_or_no_rows_finds_nothing() {
    let texts = Turn::above(&[SPIN]).screen().texts();
    assert!(!spinner_above(&texts, 0));
    assert!(!spinner_above(&texts, texts.len() + 1));
    assert!(!spinner_above(&[], 1));
}
