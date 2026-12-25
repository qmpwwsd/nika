//! The machine is never kinder than Claude: what it does not know it lists, and where Claude may
//! do harm it does the harm.

use super::{
    ESC, INTERRUPT, NOTHING, SHIFT_TAB, asking, boxed, busy, feed, has, machine, paste, shown,
};
use crate::machine::{Act, Machine, Quirk, Setup, Vim};

const ENTER: &[u8] = b"\r";

fn with_draft(draft: &str, vim: Vim) -> Machine {
    machine(Setup {
        draft: draft.to_owned(),
        vim,
        ..Setup::default()
    })
}

fn prompt() -> Machine {
    machine(Setup {
        scene: asking(),
        ..Setup::default()
    })
}

/// The column of the cursor, from 1, as the drawing leaves it.
fn cursor_col(machine: &Machine) -> String {
    let drawn = String::from_utf8(machine.draw()).unwrap();
    let (_, col) = drawn.rsplit_once(';').unwrap();
    col.to_owned()
}

#[test]
fn neg_a_key_without_a_reaction_is_listed_and_changes_nothing() {
    let unknown: [&[u8]; 9] = [
        b"\x03",
        b"\x0b",
        b"\t",
        b"\n",
        b"\x1b[A",
        b"\x1b[3~",
        b"\x1bOA",
        b"\x1b[1;5H",
        b"\x17",
    ];
    let mut m = busy(Vim::Off);
    m.act(Act::Type("ab".to_owned()));
    let before = m.draw();
    feed(&mut m, &unknown);
    assert_eq!(m.draw(), before);
    assert_eq!(m.unhandled(), unknown.map(<[u8]>::to_vec));
}

#[test]
fn neg_a_paste_without_an_end_mark_adds_nothing() {
    let mut m = machine(Setup::default());
    m.input(b"\x1b[200~half");
    assert_eq!(boxed(&m).as_deref(), Some(""));
    assert_eq!(m.unhandled(), [b"\x1b[200~half".to_vec()]);
}

#[test]
fn neg_a_paste_without_paste_mode_is_listed() {
    let mut m = machine(Setup {
        paste_mode: false,
        ..Setup::default()
    });
    paste(&mut m, "ab");
    assert_eq!(boxed(&m).as_deref(), Some(""));
    assert_eq!(m.unhandled(), [b"\x1b[200~ab\x1b[201~".to_vec()]);
}

#[test]
fn neg_the_history_search_takes_escape_only() {
    let mut m = with_draft("", Vim::Normal);
    feed(&mut m, &[b"/", ENTER, b"z"]);
    paste(&mut m, "p");
    assert!(has(&m, "Filter history"));
    assert_eq!(m.unhandled().len(), 3);
    m.input(ESC);
    assert_eq!(boxed(&m).as_deref(), Some(""));
    assert_eq!(m.unhandled().len(), 3);
}

#[test]
fn neg_vim_normal_lists_backspace_and_other_keys() {
    let mut m = with_draft("ab", Vim::Normal);
    feed(&mut m, &[b"\x7f", b"\x15", b"x", b"/"]);
    assert_eq!(boxed(&m).as_deref(), Some("ab"));
    let listed: [&[u8]; 4] = [b"\x7f", b"\x15", b"x", b"/"];
    assert_eq!(m.unhandled(), listed.map(<[u8]>::to_vec));
}

#[test]
fn pos_enter_shift_tab_and_a_paste_answer_a_prompt() {
    let answers: [&[u8]; 5] = [ENTER, SHIFT_TAB, b"\x1b[200~x\x1b[201~", b"2", ESC];
    for answer in answers {
        let mut m = prompt();
        m.input(answer);
        assert_eq!(boxed(&m).as_deref(), Some(""), "{answer:?}");
        assert!(has(&m, "accept edits on"), "{answer:?}");
        assert_eq!(m.answered(), [answer.to_vec()]);
        assert_eq!(m.unhandled().len(), 0);
    }
}

#[test]
fn neg_other_keys_do_not_answer_a_prompt() {
    let mut m = prompt();
    let before = m.draw();
    let others: [&[u8]; 5] = [b"3", b"0", b"a", b"\x7f", b"\x1b[B"];
    feed(&mut m, &others);
    assert_eq!(m.draw(), before);
    assert_eq!(m.unhandled(), others.map(<[u8]>::to_vec));
    assert_eq!(m.answered().len(), 0);
}

#[test]
fn pos_in_vim_normal_the_cursor_stands_on_the_last_character() {
    assert_eq!(cursor_col(&with_draft("abc", Vim::Off)), "6H");
    assert_eq!(cursor_col(&with_draft("abc", Vim::Insert)), "6H");
    assert_eq!(cursor_col(&with_draft("abc", Vim::Normal)), "5H");
    assert_eq!(cursor_col(&with_draft("", Vim::Normal)), "3H");
}

#[test]
fn pos_a_typed_run_above_the_limits_becomes_a_placeholder() {
    let typed = |text: &str| {
        let mut m = machine(Setup::default());
        m.input(text.as_bytes());
        (boxed(&m).unwrap(), m.unhandled().len())
    };
    assert_eq!(typed(&"a".repeat(800)), ("a".repeat(116), 0));
    assert_eq!(typed(&"a".repeat(801)).0, "[Pasted text #1]");
    assert_eq!(typed("a\nb\nc"), ("abc".to_owned(), 2));
    assert_eq!(
        typed("a\nb\nc\nd"),
        ("[Pasted text #1 +3 lines]".to_owned(), 0)
    );
}

#[test]
fn pos_a_second_escape_in_a_row_clears_the_draft() {
    let mut m = with_draft("one\ntwo", Vim::Off);
    m.input(ESC);
    assert_eq!(boxed(&m).as_deref(), Some("one"));
    m.input(ESC);
    assert_eq!(boxed(&m).as_deref(), Some(""));
    assert!(!shown(&m).contains(&"  two".to_owned()));
}

#[test]
fn neg_a_key_between_or_a_turn_starts_the_escape_count_again() {
    let mut m = with_draft("ab", Vim::Off);
    feed(&mut m, &[ESC, b"c", ESC]);
    assert_eq!(boxed(&m).as_deref(), Some("abc"));
    m.act(Act::Type("d".to_owned()));
    m.input(ESC);
    assert_eq!(boxed(&m).as_deref(), Some("abcd"));

    let mut m = busy(Vim::Off);
    m.act(Act::Type("ab".to_owned()));
    feed(&mut m, &[ESC, ESC]);
    assert_eq!(boxed(&m).as_deref(), Some("ab"));
    assert!(!has(&m, INTERRUPT));
    m.input(ESC);
    assert_eq!(boxed(&m).as_deref(), Some(""));
}

#[test]
fn neg_no_escape_clears_the_draft_in_a_vim_mode() {
    for vim in [Vim::Insert, Vim::Normal] {
        let mut m = with_draft("ab", vim);
        feed(&mut m, &[ESC, ESC, ESC]);
        assert_eq!(boxed(&m).as_deref(), Some("ab"), "{vim:?}");
    }
}

#[test]
fn neg_a_second_escape_on_an_empty_box_is_listed() {
    let mut m = machine(Setup::default());
    feed(&mut m, &[ESC, ESC]);
    assert_eq!(m.unhandled(), [ESC.to_vec()]);
}

#[test]
fn neg_late_gives_nothing_once_a_later_drawing_went_out() {
    let mut m = Machine::new(Setup::default(), vec![Quirk::Late { nth: 1 }]);
    feed(&mut m, &[b"a", b"b"]);
    assert_eq!(m.late(), NOTHING);

    let mut m = Machine::new(Setup::default(), vec![Quirk::Late { nth: 1 }]);
    m.input(b"a");
    m.act(Act::Busy(true));
    assert_eq!(m.late(), NOTHING);
}
