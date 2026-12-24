//! `Term::repaint` (decision D-41): a viewer that reads it shows the screen of the model.

use super::{difference, named_screens, read, shown};
use crate::fixture::drawn::drawn;
use crate::term::Term;
use crate::{Filter, Profile};

const PROFILES: [Profile; 2] = [Profile::Attach, Profile::App];
/// The fixed reset of D-41, in its order.
const RESET: &str = "\x1b[?2026l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1005l\
                     \x1b[?1006l\x1b[0 q\x1b(B\x1b)B";
/// The same after the `App` filter.
const APP_RESET: &str = "\x1b[?2026l\x1b[0 q\x1b(B\x1b)B";

/// Byte inputs for states that no fixture of Task 2 holds, on a 41 x 10 screen.
const STATES: [(&str, &str); 14] = [
    ("a full row", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
    (
        "a full row of wide",
        "\x1b[1;2H\u{65e5}\u{65e5}\u{65e5}\x1b[1;40H\u{672c}",
    ),
    (
        "a full last row",
        "\x1b[10;1Haaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ),
    ("a full row, then LF", "\x1b[1;41Hz\n"),
    ("a full row, then two LF", "\x1b[41m\x1b[1;41Hz\x1b[0m\n\n"),
    ("a full row, then erased", "\x1b[1;41Hz\x1b[K"),
    (
        "wrapped rows",
        "0123456789012345678901234567890123456789012345678901234567890123456789",
    ),
    (
        "a wrapped row, then blank",
        "0123456789012345678901234567890123456789012\r\x1b[K",
    ),
    (
        "erased with a colour",
        "text\x1b[2;3H\x1b[44m\x1b[K\x1b[5;1H\x1b[7X\x1b[0m",
    ),
    (
        "styles",
        "\x1b[1;3;4;7;38;5;200;48;2;1;2;3mA\x1b[2mB\x1b[22;92;105mC\x1b[0mD",
    ),
    (
        "marks and selectors",
        "e\u{301}\u{26a0}\u{fe0f}x\x1b[2;1H \u{301}",
    ),
    ("a selector at the end", "\x1b[1;40H\u{26a0}\u{fe0f}"),
    ("a hidden cursor", "a\x1b[?25l\x1b[4;9H"),
    (
        "modes",
        "\x1b[?1h\x1b=\x1b[?2004h\x1b[?1002h\x1b[?1005h\x1b[3 q\x1b[?1049hz",
    ),
];

/// Every corpus entry of Task 2 and the states above: name, size and bytes.
fn entries() -> Vec<(String, u16, u16, Vec<u8>)> {
    let corpora = [
        ("dialog", crate::dialog::corpus_screens()),
        ("survey", crate::survey::corpus_screens()),
        ("draft", crate::draft::corpus_screens()),
        ("turn", crate::turn::corpus_screens()),
        ("marks", crate::marks::corpus_screens()),
    ];
    let mut fixtures: Vec<(String, _)> = named_screens()
        .into_iter()
        .map(|(name, screen)| (name.to_owned(), screen))
        .collect();
    for (name, screens) in corpora {
        let numbered = screens.into_iter().enumerate();
        fixtures.extend(numbered.map(|(at, screen)| (format!("{name} {at}"), screen)));
    }
    let drawn_fixtures = fixtures.into_iter().map(|(name, fixture)| {
        let expected = shown(&fixture);
        let rows = u16::try_from(expected.rows.len()).unwrap();
        (name, expected.cols, rows, drawn(&expected))
    });
    let states = STATES
        .iter()
        .map(|&(name, bytes)| (name.to_owned(), 41, 10, bytes.as_bytes().to_vec()));
    drawn_fixtures.chain(states).collect()
}

/// A model as the host holds it: fed with the `Attach` output.
fn model(cols: u16, rows: u16, bytes: &[u8]) -> Term {
    read(cols, rows, &Filter::new(Profile::Attach).feed(bytes))
}

/// The first difference between what two terminals show and tell.
fn told(expected: &Term, got: &Term) -> Option<String> {
    let paste = (expected.bracketed_paste(), got.bracketed_paste());
    if paste.0 != paste.1 {
        return Some(format!("bracketed paste: {paste:?}"));
    }
    difference(&expected.screen(), &got.screen())
}

fn repaint(term: &Term, profile: Profile) -> String {
    String::from_utf8(term.repaint(profile, false)).unwrap()
}

#[test]
fn pos_a_repaint_gives_the_same_screen() {
    let mut differ = Vec::new();
    for (name, cols, rows, bytes) in entries() {
        let source = model(cols, rows, &bytes);
        for profile in PROFILES {
            let sent = source.repaint(profile, false);
            let fresh = read(cols, rows, &sent);
            let filled = "\x1b[45;1m\u{65e5}X".repeat(2000);
            let mut used = read(cols, rows, filled.as_bytes());
            used.feed(&sent);
            for (to, viewer) in [("fresh", &fresh), ("used", &used)] {
                if let Some(found) = told(&source, viewer) {
                    differ.push(format!("{name}, {profile:?}, {to}: {found}"));
                }
            }
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}

#[test]
fn pos_a_repaint_restores_paste_mode_cursor_and_alternate_screen() {
    let source = model(80, 24, b"\x1b[?2004h\x1b[?25l\x1b[?1049hhi");
    let fresh = read(80, 24, &source.repaint(Profile::Attach, false));
    assert!(fresh.bracketed_paste());
    assert!(!fresh.screen().cursor.visible);
    assert!(fresh.screen().alt);
    assert_eq!(told(&source, &fresh), None);

    let plain = model(80, 24, b"hi");
    let mut viewer = read(80, 24, b"\x1b[?1049h\x1b[?25l\x1b[?2004hold");
    viewer.feed(&plain.repaint(Profile::Attach, false));
    assert!(!viewer.screen().alt);
    assert!(viewer.screen().cursor.visible);
    assert!(!viewer.bracketed_paste());
}

/// The screen does not show the input modes, so they are compared as `vt100` writes them.
#[test]
fn pos_an_attach_repaint_switches_the_input_modes_on() {
    let source = model(80, 24, b"\x1b[?1h\x1b=\x1b[3 q\x1b[?1002h\x1b[?1005hhi");
    let state = |term: &Term| term.parser.screen().state_formatted();
    let expected = state(&source);
    // With a mode that is off in the model, both sides would agree on nothing.
    for on in [
        "\x1b[?1h",
        "\x1b=",
        "\x1b[3 q",
        "\x1b[?1002h",
        "\x1b[?1005h",
    ] {
        assert!(expected.contains(on), "{on:?} not in {expected:?}");
    }
    let sent = source.repaint(Profile::Attach, false);
    let mut used = read(80, 24, b"\x1b[?1003h\x1b[?1006h\x1b[5 qold");
    used.feed(&sent);
    assert_eq!(state(&read(80, 24, &sent)), expected);
    assert_eq!(state(&used), expected);
}

#[test]
fn neg_an_app_repaint_has_no_mouse_mode() {
    let source = model(80, 24, b"\x1b[?1003h\x1b[?1006hhi");
    let app = String::from_utf8(source.repaint(Profile::App, true)).unwrap();
    let attach = String::from_utf8(source.repaint(Profile::Attach, true)).unwrap();
    for mode in ["?1003", "?1006"] {
        assert!(!app.contains(mode), "{app:?}");
        assert!(attach.contains(&format!("{mode}h")), "{attach:?}");
    }
    assert!(attach.ends_with("\x1b[?1004h"), "{attach:?}");
    assert!(!app.contains("?1004"), "{app:?}");
    assert!(!repaint(&source, Profile::Attach).contains("?1004h"));
}

#[test]
fn pos_a_repaint_switches_off_what_a_viewer_had_on() {
    let mut viewer = read(
        80,
        24,
        b"\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1005h\x1b[?1006h\x1b[?2004h\x1b[?1h\x1b=\
          \x1b[5 q\x1b[?1049h\x1b[3;10r\x1b(0",
    );
    let source = model(80, 24, b"hi");
    viewer.feed(&source.repaint(Profile::Attach, false));
    let state = |term: &Term| {
        let screen = term.parser.screen();
        (screen.state_formatted(), screen.alternate_screen())
    };
    assert_eq!(state(&viewer), state(&source));
    viewer.feed(b"q");
    assert_eq!(viewer.screen().rows[0].text(), "hiq");
    assert!(repaint(&source, Profile::Attach).starts_with(&format!("{RESET}\x1b[?1049l\x1b[r")));
    assert!(repaint(&source, Profile::App).starts_with(&format!("{APP_RESET}\x1b[?1049l\x1b[r")));
}

/// The one state found that a repaint cannot give: a narrow character that U+FE0F widens in the
/// bottom right cell. `vt100` scrolls first and then looks for the character on the new row, so
/// it leaves a wide cell without its second half; no bytes draw that on another row.
#[test]
fn neg_a_character_widened_in_the_bottom_right_cell_is_not_restored() {
    let source = model(40, 10, "\x1b[10;40H6\u{fe0f}".as_bytes());
    let fresh = read(40, 10, &source.repaint(Profile::Attach, false));
    let found = told(&source, &fresh).unwrap();
    assert!(
        found.starts_with("row 8, column 39: \"6\\u{fe0f}\" Lead"),
        "{found}"
    );
}

#[test]
fn pos_a_repaint_passes_its_own_filter_unchanged() {
    for (name, cols, rows, bytes) in entries() {
        let sent = model(cols, rows, &bytes).repaint(Profile::Attach, true);
        assert_eq!(Filter::new(Profile::Attach).feed(&sent), sent, "{name}");
    }
}
