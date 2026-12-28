//! What the machine draws and how it reacts to nika's writes.

mod strict;

use super::{Act, Machine, ModeLine, Quirk, Scene, Setup, Vim};

const NOTHING: &[u8] = b"";
const PROMPT: &str = "\u{276f}\u{a0}";
const INTERRUPT: &str = "esc to interrupt";
const ESC: &[u8] = b"\x1b";
const SHIFT_TAB: &[u8] = b"\x1b[Z";

/// The rows of a drawing, without its escape sequences.
fn rows(drawn: &[u8]) -> Vec<String> {
    let text = String::from_utf8(drawn.to_vec()).unwrap();
    let mut plain = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            chars.find(char::is_ascii_alphabetic);
        } else {
            plain.push(c);
        }
    }
    plain.split("\r\n").map(str::to_owned).collect()
}

fn shown(machine: &Machine) -> Vec<String> {
    rows(&machine.draw())
}

fn has(machine: &Machine, text: &str) -> bool {
    shown(machine).iter().any(|row| row.contains(text))
}

/// The first row of the input box, without the glyph.
fn boxed(machine: &Machine) -> Option<String> {
    shown(machine)
        .iter()
        .find_map(|row| row.strip_prefix(PROMPT).map(str::to_owned))
}

fn feed(machine: &mut Machine, writes: &[&[u8]]) {
    for write in writes {
        machine.input(write);
    }
}

fn machine(setup: Setup) -> Machine {
    Machine::new(setup, Vec::new())
}

fn busy(vim: Vim) -> Machine {
    machine(Setup {
        busy: true,
        vim,
        ..Setup::default()
    })
}

fn asking() -> Scene {
    Scene::Prompt {
        question: "Do you want to proceed?".to_owned(),
        options: vec!["Yes".to_owned(), "No".to_owned()],
    }
}

#[test]
fn pos_the_first_drawing_has_the_box_and_the_mode_line() {
    let first = machine(Setup::default());
    assert_eq!(boxed(&first).as_deref(), Some(""));
    assert!(has(&first, "accept edits on"));
    assert!(!has(&first, INTERRUPT));
    let drawn = String::from_utf8(first.draw()).unwrap();
    assert!(drawn.contains("\x1b[?1049h") && drawn.contains("\x1b[?2004h"));
    let bare = machine(Setup {
        alt: false,
        paste_mode: false,
        ..Setup::default()
    });
    let drawn = String::from_utf8(bare.draw()).unwrap();
    assert!(!drawn.contains("\x1b[?1049h") && !drawn.contains("\x1b[?2004h"));
}

#[test]
fn pos_typed_text_shows_in_the_box_and_enter_sends_it() {
    let mut m = machine(Setup::default());
    let drawn = m.input(b"hi");
    assert!(rows(&drawn).contains(&format!("{PROMPT}hi")));
    m.input(b"\r");
    assert_eq!(boxed(&m).as_deref(), Some(""));
    assert!(has(&m, INTERRUPT));
    assert!(!m.exited());
}

#[test]
fn neg_enter_on_an_empty_box_sends_nothing() {
    let mut m = machine(Setup::default());
    m.input(b"\r");
    assert!(!has(&m, INTERRUPT));
}

#[test]
fn pos_slash_exit_and_enter_end_the_program() {
    let mut m = machine(Setup::default());
    feed(&mut m, &[b"/exit", b"\r"]);
    assert!(m.exited());
    assert_eq!(m.draw(), NOTHING);
    assert_eq!(m.input(b"a"), NOTHING);
}

#[test]
fn neg_slash_exit_without_enter_does_not_end_it() {
    let mut m = machine(Setup::default());
    m.input(b"/exit");
    assert!(!m.exited());
    assert_eq!(boxed(&m).as_deref(), Some("/exit"));
}

#[test]
fn pos_backspace_and_ctrl_u_remove_from_the_box() {
    let mut m = machine(Setup::default());
    feed(&mut m, &[b"abc", b"\x7f"]);
    assert_eq!(boxed(&m).as_deref(), Some("ab"));
    m.input(b"\x15");
    assert_eq!(boxed(&m).as_deref(), Some(""));
    // Two lines take three presses: the text, the newline, the first line.
    let mut m = machine(Setup {
        draft: "one\ntwo".to_owned(),
        ..Setup::default()
    });
    m.input(b"\x15");
    assert!(!has(&m, "two"));
    m.input(b"\x15");
    assert_eq!(boxed(&m).as_deref(), Some("one"));
    m.input(b"\x15");
    assert_eq!(boxed(&m).as_deref(), Some(""));
}

#[test]
fn pos_a_long_draft_wraps_and_ctrl_u_takes_the_last_row_only() {
    let mut m = machine(Setup::default());
    m.input("a".repeat(120).as_bytes());
    assert_eq!(boxed(&m), Some("a".repeat(116)));
    assert!(shown(&m).contains(&"  aaaa".to_owned()));
    m.input(b"\x15");
    assert_eq!(boxed(&m), Some("a".repeat(116)));
    assert!(!shown(&m).contains(&"  aaaa".to_owned()));
}

#[test]
fn pos_a_paste_is_added_with_its_newlines() {
    let mut m = machine(Setup::default());
    feed(&mut m, &[b"x", b"\x1b[200~one\ntwo\x1b[201~"]);
    assert_eq!(boxed(&m).as_deref(), Some("xone"));
    assert!(shown(&m).contains(&"  two".to_owned()));
}

fn paste(machine: &mut Machine, text: &str) {
    machine.input(format!("\x1b[200~{text}\x1b[201~").as_bytes());
}

/// The first row of the box after one paste into an empty box.
fn pasted(text: &str) -> String {
    let mut m = machine(Setup::default());
    paste(&mut m, text);
    boxed(&m).unwrap()
}

#[test]
fn pos_a_paste_above_800_characters_becomes_a_placeholder() {
    assert_eq!(pasted(&"a".repeat(800)), "a".repeat(116));
    assert_eq!(pasted(&"a".repeat(801)), "[Pasted text #1]");
}

#[test]
fn pos_a_paste_of_3_newlines_becomes_a_placeholder_with_the_count() {
    assert_eq!(pasted("a\nb\nc"), "a");
    assert_eq!(pasted("a\nb\nc\nd"), "[Pasted text #1 +3 lines]");
    let long = format!("{}\n", "a".repeat(800));
    assert_eq!(pasted(&long), "[Pasted text #1 +1 lines]");
}

#[test]
fn pos_placeholders_count_up_over_the_session() {
    let mut m = machine(Setup::default());
    paste(&mut m, "\n\n\n");
    paste(&mut m, &"a".repeat(801));
    assert!(has(&m, "[Pasted text #1 +3 lines][Pasted text #2]"));
}

#[test]
fn pos_escape_stops_a_turn_and_in_vim_insert_only_the_second_does() {
    let mut m = busy(Vim::Off);
    m.input(ESC);
    assert!(!has(&m, INTERRUPT));

    let mut m = busy(Vim::Insert);
    assert!(has(&m, "-- INSERT --"));
    m.input(ESC);
    assert!(!has(&m, "-- INSERT --"));
    assert!(has(&m, INTERRUPT));
    m.input(ESC);
    assert!(!has(&m, INTERRUPT));
}

#[test]
fn pos_vim_normal_takes_i_and_slash_and_no_other_letter() {
    let mut m = machine(Setup {
        vim: Vim::Normal,
        ..Setup::default()
    });
    m.input(b"x");
    assert_eq!(boxed(&m).as_deref(), Some(""));
    assert!(!has(&m, "-- INSERT --"));
    m.input(b"/");
    assert!(has(&m, "Esc i / for slash commands"));
    assert_eq!(boxed(&m), None);
    m.input(b"z");
    m.input(ESC);
    assert_eq!(boxed(&m).as_deref(), Some(""));
    feed(&mut m, &[b"i", b"/x"]);
    assert!(has(&m, "-- INSERT --"));
    assert_eq!(boxed(&m).as_deref(), Some("/x"));
}

#[test]
fn pos_shift_tab_goes_through_the_cycle() {
    let mut m = machine(Setup::default());
    m.input(SHIFT_TAB);
    assert!(has(&m, "plan mode on"));
    m.input(SHIFT_TAB);
    assert!(has(&m, "manual mode on"));
    m.input(SHIFT_TAB);
    assert!(has(&m, "accept edits on"));
}

#[test]
fn neg_shift_tab_while_busy_changes_the_mode_only() {
    let mut m = busy(Vim::Off);
    m.input(SHIFT_TAB);
    assert!(has(&m, "plan mode on"));
    assert!(has(&m, INTERRUPT));
}

#[test]
fn pos_a_digit_or_escape_closes_a_prompt() {
    let ask = || {
        machine(Setup {
            busy: true,
            scene: asking(),
            ..Setup::default()
        })
    };
    let mut m = ask();
    assert!(has(&m, "\u{276f} 1. Yes") && has(&m, "Esc to cancel"));
    assert_eq!(boxed(&m), None);
    m.input(b"2");
    assert_eq!(boxed(&m).as_deref(), Some(""));
    assert!(has(&m, INTERRUPT));

    let mut m = ask();
    m.input(ESC);
    assert_eq!(boxed(&m).as_deref(), Some(""));
    assert!(!has(&m, INTERRUPT));
}

#[test]
fn pos_rows_of_a_scene_and_of_an_act_stand_around_the_box() {
    let mut m = machine(Setup {
        scene: Scene::Rows {
            above: vec!["a menu row".to_owned()],
            footer: vec!["paste again to expand".to_owned()],
        },
        ..Setup::default()
    });
    assert!(has(&m, "a menu row") && has(&m, "paste again"));
    assert!(!has(&m, "accept edits on"));
    let drawn = rows(&m.act(Act::Rows(vec!["some output".to_owned()])));
    assert_eq!(drawn.first().map(String::as_str), Some("some output"));
}

#[test]
fn pos_the_ghost_is_dim_until_the_first_edit() {
    let mut m = machine(Setup {
        ghost: Some("run the tests".to_owned()),
        ..Setup::default()
    });
    let drawn = String::from_utf8(m.draw()).unwrap();
    assert!(drawn.contains("\x1b[2mrun the tests\x1b[22m"));
    m.input(b"a");
    assert!(!has(&m, "run the tests"));
}

#[test]
fn pos_an_act_changes_the_screen_without_a_write() {
    let mut m = machine(Setup::default());
    m.act(Act::Type("ab".to_owned()));
    assert_eq!(boxed(&m).as_deref(), Some("ab"));
    m.act(Act::Busy(true));
    assert!(has(&m, "Kneading"));
    m.act(Act::Mode(ModeLine::Bypass));
    assert!(has(&m, "bypass permissions on"));
    m.act(Act::Scene(asking()));
    assert!(has(&m, "Do you want to proceed?"));
    m.act(Act::Exit);
    assert!(m.exited());
    assert_eq!(m.log().len(), 0);
}

#[test]
fn pos_a_quirk_swallows_the_nth_write_or_acts_after_it() {
    let mut m = Machine::new(
        Setup::default(),
        vec![
            Quirk::Swallow { nth: 2 },
            Quirk::Then {
                nth: 3,
                act: Act::Scene(asking()),
            },
        ],
    );
    feed(&mut m, &[b"a", b"b"]);
    assert_eq!(boxed(&m).as_deref(), Some("a"));
    let drawn = rows(&m.input(b"c"));
    assert!(drawn.iter().any(|row| row.contains("Do you want")));
    m.input(ESC);
    assert_eq!(boxed(&m).as_deref(), Some("ac"));
    assert_eq!(m.log().len(), 4);
}

#[test]
fn pos_a_late_quirk_keeps_the_drawing_back() {
    let mut m = Machine::new(Setup::default(), vec![Quirk::Late { nth: 1 }]);
    assert_eq!(m.late(), NOTHING);
    assert_eq!(m.input(b"a"), NOTHING);
    assert!(rows(&m.late()).contains(&format!("{PROMPT}a")));
    assert_eq!(m.late(), NOTHING);
}

#[test]
fn pos_the_log_holds_each_write_as_it_came() {
    let mut m = machine(Setup::default());
    feed(&mut m, &[b"a", ESC]);
    assert_eq!(m.log(), [b"a".to_vec(), b"\x1b".to_vec()]);
}
