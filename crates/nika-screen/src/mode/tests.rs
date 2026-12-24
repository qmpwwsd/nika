//! The footer of `test/mode.test.js`: map rows M1 and M5, and the named cases of the plan.

use super::{Footer, Mode, VimMark, footer, vim_mark};
use crate::fixture::{row, screen, spans};
use crate::footer::PROMPT_ROWS;
use crate::screen::{Color, Row, Screen, Style};

const AUTO: &str = "\u{23f5}\u{23f5} auto mode on";
const MANUAL: &str = "\u{23f8} manual mode on";
const ACCEPT: &str = "\u{23f5}\u{23f5} accept edits on";
const PLAN: &str = "\u{23f8} plan mode on";
const DONT_ASK: &str = "\u{23f5}\u{23f5} don't ask on";
const BOX: [&str; 2] = [
    "\u{2502} > \u{2502}",
    "\u{2570}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{256f}",
];
const SUFFIX: &str = " (shift+tab to cycle) \u{b7} \u{2190} for agents";
const PHRASES: [(Mode, &str); 5] = [
    (Mode::Auto, AUTO),
    (Mode::Manual, MANUAL),
    (Mode::AcceptEdits, ACCEPT),
    (Mode::Plan, PLAN),
    (Mode::DontAsk, DONT_ASK),
];

fn screen_of(rows: &[&str]) -> Screen {
    screen(120, rows.iter().map(|text| row(text)).collect(), None)
}

/// The footer of the box followed by `last`.
fn boxed(last: &str) -> Footer {
    footer(&screen_of(&[BOX[0], BOX[1], last]))
}

fn alone(last: &str) -> Footer {
    footer(&screen_of(&[last]))
}

#[test]
fn pos_each_mode_line_reads_as_its_mode() {
    for (line, mode) in [
        (
            "  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)",
            Mode::AcceptEdits,
        ),
        ("  \u{23f8} plan mode on (shift+tab to cycle)", Mode::Plan),
        (
            "  \u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle)",
            Mode::BypassPermissions,
        ),
    ] {
        assert_eq!(
            footer(&screen_of(&["text", "", line])),
            Footer::Mode(mode),
            "{line}"
        );
    }
}

#[test]
fn neg_an_empty_or_strange_screen_has_no_mode() {
    for rows in [&[][..], &["", ""], &["? for help me"]] {
        assert_eq!(footer(&screen_of(rows)), Footer::Unknown, "{rows:?}");
    }
}

#[test]
fn neg_a_quoted_footer_above_the_real_one_is_not_the_mode() {
    let quoted = "\u{23f8} plan mode on (shift+tab to cycle)";
    let real = "  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)";
    assert_eq!(
        footer(&screen_of(&[quoted, BOX[0], BOX[1], real])),
        Footer::Mode(Mode::AcceptEdits)
    );
    assert_eq!(
        footer(&screen_of(&[quoted, BOX[0], BOX[1], "? for shortcuts"])),
        Footer::Unknown
    );
}

#[test]
fn neg_an_unknown_segment_makes_the_mode_unknown() {
    for line in [
        "see auto mode on the status line",
        "Press shift+tab to leave plan mode",
        "new mode \u{b7} \u{23f5}\u{23f5} auto mode on",
        "\u{25cf} \u{23f5}\u{23f5} accept edits on",
    ] {
        assert_eq!(boxed(line), Footer::Unknown, "{line}");
    }
}

#[test]
fn pos_the_shell_footer_is_a_footer_without_a_mode() {
    for line in [
        "  ! for shell mode",
        "-- INSERT -- ! for shell mode",
        "! for shell mode",
    ] {
        assert_eq!(boxed(line), Footer::Shell, "{line}");
    }
}

#[test]
fn neg_a_shell_footer_is_read_strictly() {
    for line in [
        "-- NORMAL -- ! for shell mode",
        "   ! for shell mode",
        "! For Shell Mode",
        "  see ! for shell mode",
    ] {
        assert_eq!(boxed(line), Footer::Unknown, "{line}");
    }
}

#[test]
fn neg_only_ascii_case_is_folded_in_a_mode_line() {
    // U+212A is the Kelvin sign: Unicode lower-casing would turn it into `k`.
    assert_eq!(boxed("don't as\u{212a}"), Footer::Unknown);
}

#[test]
fn pos_the_vim_mark_is_read_from_the_footer_row() {
    for (line, mark) in [
        (
            "  -- INSERT -- \u{23f5}\u{23f5} auto mode on",
            VimMark::Insert,
        ),
        ("-- NORMAL -- \u{23f8} plan mode on", VimMark::Normal),
        ("  -- INSERT --", VimMark::Insert),
        ("-- INSERT -- ! for shell mode", VimMark::Insert),
        ("\u{a0}\u{a0}-- INSERT\u{a0}-- auto mode", VimMark::Insert),
    ] {
        assert_eq!(vim_mark(&screen_of(&["text", line])), Some(mark), "{line}");
    }
}

#[test]
fn neg_no_vim_mark_away_from_the_start_of_the_footer_row() {
    for rows in [
        &[][..],
        &["-- INSERT --", "? for shortcuts"],
        &["   -- INSERT -- auto mode"],
        &["auto mode on -- INSERT --"],
        &["-- insert -- auto mode"],
    ] {
        assert_eq!(vim_mark(&screen_of(rows)), None, "{rows:?}");
    }
}

// M1: constants.

#[test]
fn pos_the_prompt_window_holds_the_contract_value() {
    assert_eq!(PROMPT_ROWS, 15);
}

// M5: modeFromRows: footer.

#[test]
fn pos_each_footer_phrase_in_the_last_row_maps_to_its_mode() {
    for (mode, phrase) in PHRASES {
        let got = footer(&screen_of(&[
            "some transcript line",
            BOX[0],
            BOX[1],
            phrase,
        ]));
        assert_eq!(got, Footer::Mode(mode), "{phrase}");
        assert_eq!(boxed(&phrase.to_ascii_uppercase()), got, "{phrase}");
    }
}

#[test]
fn pos_the_positive_manual_marker_maps_to_manual() {
    assert_eq!(boxed(MANUAL), Footer::Mode(Mode::Manual));
}

#[test]
fn pos_a_phrase_split_across_spans_still_matches() {
    let bold = Style {
        fg: Color::Index(147),
        ..Style::default()
    };
    let split = spans(&[
        ("\u{23f5}\u{23f5} ac", Style::default()),
        ("cept ed", bold),
        ("its on", Style::default()),
    ]);
    let rows: Vec<Row> = vec![row(BOX[0]), row(BOX[1]), split];
    assert_eq!(
        footer(&screen(120, rows, None)),
        Footer::Mode(Mode::AcceptEdits)
    );
}

#[test]
fn pos_the_shortest_distinctive_token_alone_matches() {
    for (line, mode) in [
        ("auto mode", Mode::Auto),
        ("manual mode", Mode::Manual),
        ("accept edits", Mode::AcceptEdits),
        ("plan mode", Mode::Plan),
        ("don't ask", Mode::DontAsk),
    ] {
        assert_eq!(alone(line), Footer::Mode(mode), "{line}");
    }
}

#[test]
fn pos_the_vim_prefix_and_the_cycle_suffix_do_not_disturb_matching() {
    for (mode, phrase) in PHRASES {
        for prefix in ["-- INSERT --", "-- NORMAL --"] {
            let line = format!("{prefix} {phrase}{SUFFIX}");
            assert_eq!(boxed(&line), Footer::Mode(mode), "{line}");
        }
    }
}

#[test]
fn pos_a_typographic_apostrophe_in_dont_ask_matches() {
    assert_eq!(
        boxed("\u{23f5}\u{23f5} don\u{2019}t ask on"),
        Footer::Mode(Mode::DontAsk)
    );
}

#[test]
fn pos_matching_is_case_insensitive() {
    assert_eq!(
        alone("\u{23f5}\u{23f5} AUTO MODE ON"),
        Footer::Mode(Mode::Auto)
    );
    assert_eq!(alone("Plan Mode"), Footer::Mode(Mode::Plan));
}

#[test]
fn pos_trailing_blank_rows_are_skipped() {
    let rows = [BOX[0], BOX[1], PLAN, "", "   ", "", ""];
    assert_eq!(footer(&screen_of(&rows)), Footer::Mode(Mode::Plan));
}

#[test]
fn pos_a_status_line_above_the_footer_is_ignored() {
    for (status, last, mode) in [
        ("plan mode \u{b7} main \u{2713}", AUTO, Mode::Auto),
        ("auto mode \u{b7} main", MANUAL, Mode::Manual),
    ] {
        let rows = [status, BOX[0], BOX[1], last];
        assert_eq!(footer(&screen_of(&rows)), Footer::Mode(mode), "{status}");
    }
}

#[test]
fn pos_a_styled_capture_reads_its_mode() {
    let colour = Style {
        fg: Color::Index(73),
        ..Style::default()
    };
    let rows = vec![
        row("transcript"),
        row(BOX[0]),
        spans(&[(PLAN, colour), (SUFFIX, Style::default())]),
        row(""),
    ];
    assert_eq!(footer(&screen(80, rows, None)), Footer::Mode(Mode::Plan));
}

#[test]
fn pos_an_unrecognized_footer_with_bypass_gives_bypass_permissions() {
    assert_eq!(
        boxed("\u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle)"),
        Footer::Mode(Mode::BypassPermissions)
    );
    assert_eq!(alone("BYPASS"), Footer::Mode(Mode::BypassPermissions));
}

#[test]
fn neg_empty_or_all_blank_rows_give_unknown() {
    assert_eq!(footer(&screen_of(&[])), Footer::Unknown);
    assert_eq!(footer(&screen_of(&["", "  ", ""])), Footer::Unknown);
}

#[test]
fn neg_no_phrase_and_no_manual_marker_gives_unknown() {
    let rows = ["hello", BOX[0], BOX[1], "? for shortcuts"];
    assert_eq!(footer(&screen_of(&rows)), Footer::Unknown);
    for line in ["\u{23f8} mode on", "\u{23f5}\u{23f5} accept on"] {
        assert_eq!(boxed(line), Footer::Unknown, "{line}");
    }
}

#[test]
fn neg_a_phrase_only_above_the_last_non_blank_row_gives_unknown() {
    for rows in [
        &[AUTO, "? for shortcuts"][..],
        &[PLAN, BOX[0], BOX[1], "main \u{2713}", "", ""],
        &["bypass", BOX[0], BOX[1], "? for shortcuts"],
    ] {
        assert_eq!(footer(&screen_of(rows)), Footer::Unknown, "{rows:?}");
    }
}

#[test]
fn neg_slash_menu_rows_in_place_of_the_footer_give_unknown() {
    let menu = [
        BOX[0],
        BOX[1],
        "/model       Switch the model",
        "/permissions Manage allow, ask and deny rules",
        "/plan        Enter plan mode",
    ];
    assert_eq!(footer(&screen_of(&menu)), Footer::Unknown);
    for line in [
        "  /plan        Enter plan mode",
        "\u{276f} /plan      Enter plan mode",
    ] {
        assert_eq!(boxed(line), Footer::Unknown, "{line}");
    }
}

#[test]
fn neg_a_token_that_is_not_at_the_start_of_the_last_row_gives_unknown() {
    for line in [
        "docs/plan mode notes.md",
        "Press shift+tab to leave plan mode",
        "  ! for bash mode   shift + tab to auto-accept edits",
        "        plan mode",
        "\u{2502} /plan  Enter plan mode",
        "see auto mode on the status line",
        "\u{2502} \u{23f8} manual mode on",
    ] {
        assert_eq!(boxed(line), Footer::Unknown, "{line}");
    }
}

#[test]
fn neg_bypass_not_at_the_start_or_in_a_file_name_gives_unknown() {
    for line in [
        "bypass.js",
        "bypass/list.txt",
        "docs bypass notes",
        "\u{2502} bypass permissions on",
        "        bypass",
        "bypassing the check",
        "bypassed",
    ] {
        assert_eq!(boxed(line), Footer::Unknown, "{line}");
    }
}

#[test]
fn pos_up_to_two_spaces_match_and_the_first_token_decides() {
    let accept = format!("{ACCEPT} (shift+tab to cycle to plan mode)");
    let plan_auto = format!("{PLAN} \u{b7} leave auto mode off");
    let plan_bypass = format!("{PLAN} \u{b7} bypass");
    let normal = format!("-- NORMAL -- \u{23f5}\u{23f5} bypass permissions on{SUFFIX}");
    for (line, mode) in [
        (" \u{23f8} plan mode on", Mode::Plan),
        ("  plan mode", Mode::Plan),
        (accept.as_str(), Mode::AcceptEdits),
        (plan_auto.as_str(), Mode::Plan),
        (plan_bypass.as_str(), Mode::Plan),
        (
            "\u{23f5}\u{23f5} bypassPermissions on",
            Mode::BypassPermissions,
        ),
        (normal.as_str(), Mode::BypassPermissions),
    ] {
        assert_eq!(boxed(line), Footer::Mode(mode), "{line}");
    }
}

#[test]
fn neg_a_phrase_quoted_in_transcript_text_gives_unknown() {
    let quote = "The footer shows \u{23f5}\u{23f5} auto mode on when it is active and plan mode \
                 otherwise.";
    let rows = [quote, "", BOX[0], BOX[1], "? for shortcuts"];
    assert_eq!(footer(&screen_of(&rows)), Footer::Unknown);
}

#[test]
fn neg_a_permission_prompt_covering_the_footer_gives_unknown() {
    let rows = [
        "Do you want to proceed?",
        "\u{276f} 1. Yes, and switch to auto mode",
        "  2. No",
        "Esc to cancel \u{b7} Tab to amend",
    ];
    assert_eq!(footer(&screen_of(&rows)), Footer::Unknown);
}
