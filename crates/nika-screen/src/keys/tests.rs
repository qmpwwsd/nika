//! The cases of the brief, and the port of the paste text cases of `test/keys.test.js`.

mod hostile;

use super::{
    CHUNK_CHARS, InputPiece, KEYS_MAX, LiveInput, NamedKey, PASTE_MAX, TEXT_MAX, bracketed, chunks,
    classify, paste_text, typed_text,
};

fn text(s: &str) -> InputPiece {
    InputPiece::Text(s.to_owned())
}

fn paste(s: &str) -> InputPiece {
    InputPiece::Paste(s.to_owned())
}

fn key(k: NamedKey) -> InputPiece {
    InputPiece::Key(k)
}

fn pieces(data: &str, want: Vec<InputPiece>, dropped: usize) {
    assert_eq!(
        classify(data),
        LiveInput::Pieces {
            pieces: want,
            dropped
        },
        "{data:?}"
    );
}

fn loose(data: &str) {
    assert_eq!(classify(data), LiveInput::LooseBreak, "{data:?}");
}

#[test]
fn pos_each_named_key_has_the_bytes_of_the_table() {
    use NamedKey as K;
    let table: [(K, &str, &[u8]); 24] = [
        (K::Enter, "Enter", &[0x0d]),
        (K::Escape, "Escape", &[0x1b]),
        (K::Tab, "Tab", &[0x09]),
        (K::BTab, "BTab", &[0x1b, 0x5b, 0x5a]),
        (K::Up, "Up", &[0x1b, 0x5b, 0x41]),
        (K::Down, "Down", &[0x1b, 0x5b, 0x42]),
        (K::Right, "Right", &[0x1b, 0x5b, 0x43]),
        (K::Left, "Left", &[0x1b, 0x5b, 0x44]),
        (K::Home, "Home", &[0x1b, 0x5b, 0x31, 0x7e]),
        (K::End, "End", &[0x1b, 0x5b, 0x34, 0x7e]),
        (K::PPage, "PPage", &[0x1b, 0x5b, 0x35, 0x7e]),
        (K::NPage, "NPage", &[0x1b, 0x5b, 0x36, 0x7e]),
        (K::BSpace, "BSpace", &[0x7f]),
        (K::Dc, "DC", &[0x1b, 0x5b, 0x33, 0x7e]),
        (K::CtrlC, "C-c", &[0x03]),
        (K::CtrlU, "C-u", &[0x15]),
        (K::CtrlK, "C-k", &[0x0b]),
        (K::CtrlA, "C-a", &[0x01]),
        (K::CtrlE, "C-e", &[0x05]),
        (K::CtrlL, "C-l", &[0x0c]),
        (K::CtrlR, "C-r", &[0x12]),
        (K::CtrlW, "C-w", &[0x17]),
        (K::CtrlHome, "C-Home", &[0x1b, 0x5b, 0x31, 0x3b, 0x35, 0x48]),
        (K::CtrlEnd, "C-End", &[0x1b, 0x5b, 0x31, 0x3b, 0x35, 0x46]),
    ];
    for (variant, name, bytes) in table {
        assert_eq!(NamedKey::parse(name), Some(variant), "{name}");
        assert_eq!(variant.as_str(), name);
        assert_eq!(variant.bytes(), bytes, "{name}");
    }
}

#[test]
fn pos_every_key_of_the_list_is_read_back_from_its_name_and_its_bytes() {
    let mut names: Vec<&str> = NamedKey::ALL.iter().map(|k| k.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 24);
    for k in NamedKey::ALL {
        assert_eq!(NamedKey::parse(k.as_str()), Some(k));
        let data = std::str::from_utf8(k.bytes()).expect("ascii");
        pieces(data, vec![key(k)], 0);
    }
    assert_eq!(KEYS_MAX, 8);
}

#[test]
fn neg_a_name_outside_the_list_is_no_key() {
    for name in ["Space", "C-d", "enter", "C-C", "", "F1", "Enter ", "c-home"] {
        assert_eq!(NamedKey::parse(name), None, "{name:?}");
    }
}

#[test]
fn pos_text_of_1024_characters_is_taken() {
    let long = "é".repeat(TEXT_MAX);
    assert_eq!(TEXT_MAX, 1024);
    assert_eq!(typed_text(&long), Some(long.as_str()));
}

#[test]
fn neg_text_that_is_empty_too_long_or_has_a_control_is_refused() {
    let long = "a".repeat(1025);
    for bad in [
        "",
        long.as_str(),
        "a\nb",
        "a\x1b",
        "a\u{9b}",
        "\x7f",
        "a\tb",
    ] {
        assert_eq!(typed_text(bad), None, "{:?}", bad.get(..8).unwrap_or(bad));
    }
}

#[test]
fn pos_a_paste_keeps_tabs_and_line_breaks_only() {
    assert_eq!(
        paste_text("a\r\nb\rc\td\x1b[201~e").as_deref(),
        Some("a\nb\nc\td[201~e")
    );
}

#[test]
fn neg_a_paste_over_16_kib_or_of_controls_only_is_refused() {
    assert_eq!(paste_text(&"a".repeat(16_385)), None);
    assert_eq!(paste_text("\x1b\x07"), None);
    assert_eq!(paste_text(""), None);
}

#[test]
fn pos_a_paste_is_put_between_the_two_marks() {
    assert_eq!(bracketed("a\nb"), b"\x1b[200~a\nb\x1b[201~");
}

#[test]
fn pos_long_text_is_cut_in_pieces_of_700() {
    let long = "é".repeat(1024);
    let parts = chunks(&long);
    let lengths: Vec<usize> = parts.iter().map(|p| p.chars().count()).collect();
    assert_eq!(CHUNK_CHARS, 700);
    assert_eq!(lengths, [700, 324]);
    assert_eq!(parts.concat(), long);
    assert_eq!(chunks(&"x".repeat(700)).len(), 1);
    assert_eq!(chunks(""), [] as [&str; 0]);
}

#[test]
fn pos_live_text_and_keys_come_out_in_order() {
    pieces(
        "ab\x1b[Ac",
        vec![text("ab"), key(NamedKey::Up), text("c")],
        0,
    );
    pieces("a\x1b[I b", vec![text("a b")], 3);
}

#[test]
fn pos_the_other_forms_of_arrows_home_and_end_are_read() {
    use NamedKey::{Down, End, Home, Left, Right, Up};
    for (data, k) in [
        ("\x1bOA", Up),
        ("\x1bOB", Down),
        ("\x1bOC", Right),
        ("\x1bOD", Left),
        ("\x1b[H", Home),
        ("\x1bOH", Home),
        ("\x1b[F", End),
        ("\x1bOF", End),
    ] {
        pieces(data, vec![key(k)], 0);
    }
}

#[test]
fn pos_a_lone_escape_is_the_escape_key_and_nothing_is_joined() {
    pieces("\x1b", vec![key(NamedKey::Escape)], 0);
    pieces("[A", vec![text("[A")], 0);
    pieces("a\x1b", vec![text("a"), key(NamedKey::Escape)], 0);
}

#[test]
fn neg_an_unfinished_sequence_loses_its_escape_only() {
    pieces("\x1b[", vec![text("[")], 1);
    pieces("\x1b[2", vec![text("[2")], 1);
    pieces("\x1bO", vec![text("O")], 1);
    loose("\x1b[2\r");
    loose("\x1bO\r");
}

#[test]
fn neg_text_with_a_line_break_outside_a_paste_is_a_loose_break() {
    for data in [
        "ls\r",
        "a\nb",
        "\r\r",
        "\r\n",
        "\n\r",
        "\t\r",
        "\x1b[A\r",
        "\x1b[200~a\x1b[201~\r",
    ] {
        loose(data);
    }
}

#[test]
fn pos_an_enter_alone_is_the_enter_key() {
    pieces("\r", vec![key(NamedKey::Enter)], 0);
}

#[test]
fn pos_a_break_beside_dropped_content_only_is_alone() {
    pieces("\n", vec![], 1);
    pieces("\x04\r", vec![key(NamedKey::Enter)], 1);
    pieces("\x1b[I\r", vec![key(NamedKey::Enter)], 3);
}

#[test]
fn neg_mouse_focus_and_unknown_sequences_are_dropped_and_counted() {
    pieces("\x1b[<0;3;4M", vec![], 9);
    pieces("\x1b[I", vec![], 3);
    pieces("\x04", vec![], 1);
    pieces("\x1b[97;5u", vec![], 7);
    pieces("\x1bOM", vec![], 3);
    pieces("\x1b[1;5A", vec![], 6);
    pieces("\x1b[201~", vec![], 6);
    pieces("\u{9b}A", vec![text("A")], 1);
}

#[test]
fn neg_an_escape_before_a_letter_is_dropped_and_the_letter_stays() {
    pieces("\x1bb", vec![text("b")], 1);
    pieces("a\x1bbc", vec![text("abc")], 1);
}

#[test]
fn neg_two_escapes_are_dropped_whole() {
    pieces("\x1b\x1b", vec![], 2);
    pieces("\x1b\x1b[A", vec![], 4);
    pieces("\x1b\x1bOA", vec![], 4);
}

#[test]
fn neg_an_escape_before_a_line_break_is_a_loose_break() {
    loose("\x1b\r");
    loose("\x1b\n");
    loose("\x1b\x1b\r");
}

#[test]
fn neg_an_open_or_nested_paste_is_dropped_whole() {
    pieces("\x1b[200~abc", vec![], 9);
    pieces("\x1b[200~a\x1b[200~b\x1b[201~", vec![], 20);
    pieces(
        "x\x1b[200~a\x1b[200~b\x1b[201~1\x1b[201~",
        vec![text("x")],
        27,
    );
}

#[test]
fn pos_a_paste_is_one_piece_between_its_neighbours() {
    pieces(
        "a\x1b[200~1\r\n2\x1b[201~b",
        vec![text("a"), paste("1\n2"), text("b")],
        0,
    );
    pieces("\x1b\x1b[200~a\x1b[201~", vec![paste("a")], 1);
}

#[test]
fn neg_a_paste_that_leaves_nothing_is_dropped_and_counted() {
    pieces("\x1b[200~\x1b[201~", vec![], 12);
    pieces("\x1b[200~\x07\x1b[201~", vec![], 13);
}

#[test]
fn neg_debug_of_a_piece_shows_no_text() {
    for piece in [text("canary-7319"), paste("canary-7319")] {
        let shown = format!("{piece:?}");
        assert!(
            !shown.contains("canary") && !shown.contains("7319"),
            "{shown}"
        );
        assert!(shown.contains("11"), "{shown}");
    }
    let whole = format!("{:?}", classify("canary-7319"));
    assert!(!whole.contains("canary"), "{whole}");
}

#[test]
fn neg_a_line_break_beside_a_dropped_paste_is_a_loose_break() {
    let long = format!("\x1b[200~{}\x1b[201~\r", "a".repeat(PASTE_MAX + 1));
    for data in [
        long.as_str(),
        "\x1b[200~\x07\x1b[201~\r",
        "\r\x1b[200~\x1b[201~",
        "\r\x1b[200~a\x1b[200~b\x1b[201~",
        "\x1b[200~a\x1b[200~b\x1b[201~\r",
        "\r\x1b[200~abc",
        "\x1b[200~abc\r",
    ] {
        loose(data);
    }
}

#[test]
fn neg_an_escape_before_del_is_dropped_and_backspace_stays() {
    pieces("\x1b\x7f", vec![key(NamedKey::BSpace)], 1);
}

// The port of `test/keys.test.js`: "PASTE_BAD and MAX_PASTE" and the text cases of "paste".

#[test]
fn pos_max_paste_is_the_16_kb_the_paste_route_takes() {
    assert_eq!(PASTE_MAX, 16 * 1024);
    assert!(paste_text(&"a".repeat(PASTE_MAX)).is_some());
    assert_eq!(paste_text(&"a".repeat(PASTE_MAX + 1)), None);
}

#[test]
fn pos_a_paste_strips_exactly_c0_but_tab_and_newline_del_and_c1() {
    let expected_bad =
        |c: u32| c <= 0x08 || (0x0b..=0x1f).contains(&c) || (0x7f..=0x9f).contains(&c);
    for c in (0..=0xa0u32).filter(|&c| c != 0x0d) {
        let ch = char::from_u32(c).expect("a character");
        let kept = paste_text(&format!("a{ch}b")).expect("a and b stay");
        assert_eq!(kept == "ab", expected_bad(c), "U+{c:04x}");
    }
    for sample in [
        "\u{2028}",
        "\u{200d}",
        "\u{202e}",
        "\u{a0}",
        "\u{20ac}",
        "\u{1f600}",
    ] {
        assert_eq!(paste_text(sample).as_deref(), Some(sample));
    }
}

#[test]
fn neg_a_paste_keeps_a_tab_and_a_newline() {
    let plain = "plain text\nwith\ttabs";
    assert_eq!(paste_text(plain).as_deref(), Some(plain));
}

#[test]
fn pos_a_paste_of_lines_and_a_tab_is_unchanged() {
    let sent = paste_text("line one\nline two\n\tindented").expect("text");
    assert_eq!(sent, "line one\nline two\n\tindented");
    assert_eq!(sent.chars().count(), 27);
}

#[test]
fn pos_a_paste_of_exactly_16_kb_is_taken_whole() {
    let sent = paste_text(&"abc\n".repeat(4096)).expect("16 KB");
    assert_eq!(sent.len(), 16_384);
}

#[test]
fn pos_crlf_and_cr_become_lf() {
    let sent = paste_text("a\r\nb\rc\n\r\nd").expect("text");
    assert_eq!(sent, "a\nb\nc\n\nd");
    assert_eq!(sent.chars().count(), 8);
}

#[test]
fn neg_every_control_but_tab_and_newline_is_stripped_so_no_end_mark_is_forged() {
    let evil = "a\x1b[201~b\x1b[200~c\0d\x03e\x07f\x08g\x0bh\x0ci\x7fj\u{80}k\u{9b}l\u{9f}m\tn\no";
    let sent = paste_text(evil).expect("text");
    assert_eq!(sent, "a[201~b[200~cdefghijklm\tn\no");
}

#[test]
fn neg_a_paste_is_limited_in_bytes_not_characters() {
    assert_eq!(paste_text(&"x".repeat(16_385)), None);
    assert_eq!(paste_text(&"日".repeat(5462)), None);
    assert!(paste_text(&"日".repeat(5461)).is_some());
}
