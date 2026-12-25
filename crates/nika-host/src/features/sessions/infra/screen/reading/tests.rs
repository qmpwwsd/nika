use fake_claude::machine::{ModeLine, Scene, Setup, Vim};
use nika_kernel::ids::PermissionMode;
use nika_screen::mode::{Footer, Mode};

use super::super::VtScreens;
use super::super::tests::{QUESTION, State, drawn_by, expected_footer, expected_turn, states};
use super::{Ask, BoxText, FooterRead, Reading, VimRead};
use crate::features::sessions::domain::terminal::{ScreenModel, Screens};

mod sig;

/// As wide as the screen a new agent has.
fn rule() -> String {
    "\u{2500}".repeat(120)
}

/// The reading of `rows`, with the cursor on the row and column given from 1.
fn read_at(rows: &[&str], cursor: (usize, usize)) -> Reading {
    let mut screen = VtScreens.open();
    let (row, col) = cursor;
    screen.feed(format!("{}\x1b[{row};{col}H", rows.join("\r\n")).as_bytes());
    screen.reading()
}

fn read(rows: &[&str]) -> Reading {
    let mut screen = VtScreens.open();
    screen.feed(rows.join("\r\n").as_bytes());
    screen.reading()
}

fn reading_of(setup: Setup) -> Reading {
    drawn_by(setup).reading()
}

fn draft(text: &str) -> Setup {
    Setup {
        draft: text.to_owned(),
        ..Setup::default()
    }
}

fn prompt_scene() -> Scene {
    Scene::Prompt {
        question: QUESTION.to_owned(),
        options: vec!["Yes".to_owned(), "No".to_owned()],
    }
}

fn footer_of(state: State) -> FooterRead {
    let Footer::Mode(mode) = expected_footer(state) else {
        return FooterRead::Unknown;
    };
    FooterRead::Mode(match mode {
        Mode::Manual => PermissionMode::Manual,
        Mode::AcceptEdits => PermissionMode::AcceptEdits,
        Mode::Plan => PermissionMode::Plan,
        Mode::Auto => PermissionMode::Auto,
        Mode::DontAsk => PermissionMode::DontAsk,
        Mode::BypassPermissions => return FooterRead::Bypass,
    })
}

/// Port map: the contract of Task 4, on [`ScreenModel::reading`].
#[test]
fn pos_a_reading_gives_each_part_of_the_machine_back() {
    for state in states() {
        let scene = if state.asks {
            prompt_scene()
        } else {
            Scene::None
        };
        let reading = reading_of(Setup {
            mode: state.mode,
            vim: state.vim,
            busy: state.busy,
            draft: state.draft.to_owned(),
            scene,
            ..Setup::default()
        });

        assert_eq!(reading.footer, footer_of(state), "{state:?}");
        let insert = (state.vim == Vim::Insert && !state.asks).then_some(VimRead::Insert);
        assert_eq!(reading.vim, insert, "{state:?}");
        assert_eq!(reading.busy, expected_turn(state), "{state:?}");
        let ask = state.asks.then_some(Ask::Prompt { bypass: false });
        assert_eq!(reading.ask, ask, "{state:?}");
        let boxed = !state.asks && state.mode != ModeLine::Unreadable;
        let text = match state.draft {
            "" => BoxText::Empty,
            typed => BoxText::Text(typed.to_owned()),
        };
        let at_end = state.vim != Vim::Normal || state.draft.is_empty();
        let held = reading
            .input
            .as_ref()
            .map(|input| (input.text.clone(), input.cursor_at_end, input.ghost));
        assert_eq!(held, boxed.then_some((text, at_end, false)), "{state:?}");
        assert!(reading.input.iter().all(|b| b.sig.len() == 16 && !b.shell));
        let bypass = state.mode == ModeLine::Bypass && !state.asks;
        assert_eq!(reading.bypass_window, bypass, "{state:?}");
        assert!(!reading.survey && !reading.history, "{state:?}");
        assert!(reading.alt && reading.paste_mode, "{state:?}");
        assert_eq!(reading.sig.len(), 16, "{state:?}");
    }
}

#[test]
fn pos_the_screen_modes_and_a_ghost_are_read() {
    let reading = reading_of(Setup {
        alt: false,
        paste_mode: false,
        ghost: Some(" more".to_owned()),
        ..draft("abc")
    });
    assert!(!reading.alt && !reading.paste_mode);
    assert!(reading.input.is_some_and(|input| input.ghost));
}

#[test]
fn pos_the_history_search_of_vim_normal_mode_is_read() {
    let reading = read(&[
        "\u{2315} Filter history\u{2026}",
        "\u{2191}/\u{2193} to navigate \u{b7} Enter to use \u{b7} Esc to cancel \u{b7} \
         Esc i / for slash commands",
    ]);
    assert!(reading.history);
    assert_eq!(reading.input, None);
    assert!(!reading.idle());
}

#[test]
fn neg_the_history_hint_higher_up_is_scrolled_text() {
    let rule = rule();
    let reading = read(&[
        "Esc i / for slash commands",
        &rule,
        "\u{276f}\u{a0}",
        &rule,
        "  ? for shortcuts",
    ]);
    assert!(!reading.history);
}

#[test]
fn pos_the_survey_takes_the_digits_and_hides_the_box() {
    let rule = rule();
    let reading = read(&[
        "How is Claude doing this session? (optional)",
        "  1: Bad  2: Fine  3: Good  0: Dismiss",
        &rule,
        "\u{276f}\u{a0}",
        &rule,
        "  \u{23f8} plan mode on (shift+tab to cycle)",
    ]);
    assert!(reading.survey);
    assert_eq!(reading.input, None);
}

/// "Exit plan mode?": recognised, never read.
fn exit_question() -> Reading {
    let line = format!("  {}", "\u{2500}".repeat(116));
    read(&[
        "Done planning.",
        "",
        &line,
        "   Exit plan mode?",
        "",
        "    Claude wants to exit plan mode",
        "",
        "    \u{276f} 1. Yes, and switch to default (ask each time) for this session",
        "      2. No",
    ])
}

fn nudge() -> Reading {
    let rule = rule();
    read(&[
        "All done.",
        "",
        &rule,
        "  Teach auto mode about your environment?",
        "",
        "  Auto mode works better when it knows your environment.",
        "",
        "  \u{276f} 1. Yes",
        "    2. Not now",
        "    3. Don't show again",
        "",
        "  Enter to confirm \u{b7} Esc to cancel",
        &rule,
        "\u{276f}",
        &rule,
        "  -- INSERT -- \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)",
    ])
}

fn cut_off_question() -> Reading {
    let rule = rule();
    read(&[
        "  3. Type something.",
        &rule,
        "  4. Chat about this",
        "",
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel",
    ])
}

#[test]
fn pos_the_exit_question_the_nudge_and_a_cut_off_question_read_as_unread() {
    let unread = Some(Ask::Unread { notes_open: false });
    for (name, reading) in [
        ("exit", exit_question()),
        ("nudge", nudge()),
        ("cut off", cut_off_question()),
    ] {
        assert_eq!(reading.ask, unread, "{name}");
        assert!(reading.asks() && !reading.idle(), "{name}");
    }
}

#[test]
fn neg_an_open_notes_field_with_an_unknown_footer_reads_as_unread() {
    let rule = rule();
    let reading = read(&[
        &rule,
        "Which shape?",
        "",
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} n to add notes \u{b7} \
         Tab to switch questions \u{b7} ctrl+g to edit in Vim \u{b7} Esc to cancel",
    ]);
    assert_eq!(reading.footer, FooterRead::Unknown);
    assert_eq!(reading.ask, Some(Ask::Unread { notes_open: true }));
    assert!(!reading.idle());
}

#[test]
fn pos_the_imports_question_is_a_confirm() {
    let reading = read(&[
        &rule(),
        "  Allow external CLAUDE.md file imports?",
        "  External imports:",
        "    /work/shared/rules/one.md",
        "  \u{276f} No, disable external imports",
        "    Yes, allow external imports",
        "  enter to confirm \u{b7} esc to disable",
    ]);
    assert_eq!(reading.ask, Some(Ask::Confirm));
}

#[test]
fn pos_the_sig_changes_with_a_prompt_a_draft_or_the_footer() {
    let base = reading_of(draft("abc")).sig;
    let other_prompt = |question: &str| {
        reading_of(Setup {
            scene: Scene::Prompt {
                question: question.to_owned(),
                options: vec!["Yes".to_owned(), "No".to_owned()],
            },
            ..Setup::default()
        })
        .sig
    };
    let plan = reading_of(Setup {
        mode: ModeLine::Plan,
        ..draft("abc")
    });
    assert_ne!(base, reading_of(draft("abd")).sig);
    assert_ne!(base, plan.sig);
    assert_ne!(base, other_prompt(QUESTION));
    assert_ne!(
        other_prompt(QUESTION),
        other_prompt("Do you want to go on?")
    );
    assert_eq!(base, reading_of(draft("abc")).sig);
}

#[test]
fn neg_the_sig_does_not_change_with_a_spinner_or_scrolled_output() {
    let with = |above: &[&str], busy| {
        reading_of(Setup {
            busy,
            scene: Scene::Rows {
                above: above.iter().map(|&row| row.to_owned()).collect(),
                footer: vec!["  \u{23f8} plan mode on".to_owned()],
            },
            ..draft("abc")
        })
    };
    let still = with(&["one row"], false);
    let spinning = with(&["one row"], true);
    assert!(spinning.busy && !still.busy);
    assert_eq!(still.sig, spinning.sig);
    assert_eq!(still.sig, with(&["another", "and more"], false).sig);
}

#[test]
fn neg_a_bypass_mode_line_is_bypass_and_no_mode() {
    let reading = reading_of(Setup {
        mode: ModeLine::Bypass,
        ..Setup::default()
    });
    assert_eq!(reading.footer, FooterRead::Bypass);
    assert!(reading.bypass_window);
}

/// The box with `lines`, a mode line with `footer` and the cursor after the last line.
fn boxed(lines: &[&str], footer: &str, below: &[&str]) -> Reading {
    let rule = rule();
    let mut rows = vec![rule.as_str()];
    rows.extend_from_slice(lines);
    let cursor = lines.last().map_or(1, |line| line.chars().count() + 1);
    let at = (rows.len(), cursor);
    rows.extend([rule.as_str(), footer]);
    rows.extend_from_slice(below);
    read_at(&rows, at)
}

fn text_of(reading: &Reading) -> Option<&BoxText> {
    reading.input.as_ref().map(|input| &input.text)
}

const INSERT: &str = "  -- INSERT -- \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)";
const NBSP_INSERT: &str =
    "  -- INSERT\u{a0}-- \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)";

/// Port map `boxInput` 1 and 2: a no-break space in the last row changes nothing of the box.
#[test]
fn pos_a_no_break_space_in_the_mode_line_reads_as_a_space() {
    let plain = boxed(&["\u{276f}\u{a0}hello"], INSERT, &[]);
    let nbsp = boxed(&["\u{276f}\u{a0}hello"], NBSP_INSERT, &[]);
    assert_eq!(text_of(&plain), Some(&BoxText::Text("hello".to_owned())));
    assert_eq!(plain.vim, Some(VimRead::Insert));
    assert_eq!((&nbsp.input, nbsp.vim), (&plain.input, plain.vim));
    // `footer` of nika-screen reads the row as it is: an unknown footer is never idle.
    assert_eq!(nbsp.footer, FooterRead::Unknown);
    let two = boxed(&["\u{276f}\u{a0}a b", "  c"], INSERT, &[]);
    assert_eq!(text_of(&two), Some(&BoxText::Text("a b\nc".to_owned())));
    let empty = boxed(&["\u{276f}\u{a0}"], INSERT, &[]);
    assert_eq!(text_of(&empty), Some(&BoxText::Empty));
}

/// Two agents under the footer, with Claude's pointer on the row `at`.
fn agents(at: Option<usize>) -> Vec<String> {
    let lead = |row| if at == Some(row) { "\u{276f} " } else { "  " };
    let mut rows = vec![String::new(), format!("{}\u{23fa} main", lead(0))];
    rows.extend((1..=2).map(|n| {
        let head = format!("{}\u{25ef} Explore  Agent {n}", lead(n));
        format!("{head:<100}5s \u{b7} \u{2193} 23.4k tokens")
    }));
    rows
}

/// Port map `boxInput` 3.
#[test]
fn pos_the_box_reads_with_the_pointer_on_a_row_of_the_agent_list() {
    let want = boxed(&["\u{276f}\u{a0}hello"], INSERT, &[]);
    for at in [None, Some(0), Some(1), Some(2)] {
        let rows = agents(at);
        let below: Vec<&str> = rows.iter().map(String::as_str).collect();
        let reading = boxed(&["\u{276f}\u{a0}hello"], INSERT, &below);
        assert_eq!(reading.input, want.input, "{at:?}");
    }
}

/// Port map `boxInput` 4.
#[test]
fn neg_a_cursor_parked_below_the_box_is_no_box() {
    let rule = rule();
    for at in [Some(0), Some(1), None] {
        let rows = agents(at);
        let mut all = vec![rule.as_str(), "\u{276f}\u{a0}hello", &rule, INSERT];
        all.extend(rows.iter().map(String::as_str));
        let reading = read_at(&all, (all.len(), 1));
        assert_eq!(reading.input, None, "{at:?}");
        assert!(!reading.idle(), "{at:?}");
    }
}

/// Port map `boxInput` 6.
#[test]
fn neg_a_screen_with_no_row_is_no_idle_screen() {
    let reading = VtScreens.open().reading();
    assert_eq!(reading.footer, FooterRead::Unknown);
    assert_eq!(reading.input, None);
    assert_eq!(reading.ask, None);
    assert!(!reading.idle());
}
