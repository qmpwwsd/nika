//! The terminal model against the fixtures of the readers and against hand-written bytes.

mod cuts;
mod hostile;
mod repaint;
mod widths;

use super::Term;
use crate::fixture::drawn::drawn;
use crate::fixture::nudge::nudge;
use crate::fixture::tasks::task_screen;
use crate::fixture::{BoxFixture, row, screen, screen_of, spans};
use crate::screen::{Cell, Color, Cursor, Row, Screen, Size, Style, Wide};

/// `fixture` as a terminal can show it: within the sizes of a terminal, every row as wide and a
/// hidden cursor at the start.
fn shown(fixture: &Screen) -> Screen {
    let longest = fixture.rows.iter().map(|r| r.cells().len()).max();
    let cols = longest.unwrap_or(0).max(usize::from(fixture.cols)).max(40);
    let mut rows = fixture.rows.clone();
    rows.resize(rows.len().max(10), Row::new(Vec::new()));
    let cursor = if fixture.cursor.visible {
        fixture.cursor
    } else {
        Cursor {
            col: 0,
            row: 0,
            visible: false,
        }
    };
    let cols = u16::try_from(cols).unwrap();
    let mut out = screen(cols, rows, None);
    out.cursor = cursor;
    out
}

/// The first cell that differs between two screens, or `None`.
fn difference(expected: &Screen, got: &Screen) -> Option<String> {
    let part = |c: &Cell| format!("{:?} {:?} {:?}", c.text, c.wide, c.style);
    let head = |s: &Screen| (s.cols, s.rows.len(), s.cursor, s.alt);
    if head(expected) != head(got) {
        return Some(format!(
            "cols, rows, cursor, alt: {:?} and {:?}",
            head(expected),
            head(got)
        ));
    }
    for (y, (a, b)) in expected.rows.iter().zip(&got.rows).enumerate() {
        if a.cells().len() != b.cells().len() {
            return Some(format!("row {y} has another length"));
        }
        for (x, (a, b)) in a.cells().iter().zip(b.cells()).enumerate() {
            if a != b {
                return Some(format!("row {y}, column {x}: {} and {}", part(a), part(b)));
            }
        }
    }
    None
}

/// A `Term` of this size that has read `bytes`.
fn read(cols: u16, rows: u16, bytes: &[u8]) -> Term {
    let mut term = Term::new(Size::new(cols, rows).unwrap());
    term.feed(bytes);
    term
}

fn agree(name: &str, fixture: &Screen) {
    let expected = shown(fixture);
    let rows = u16::try_from(expected.rows.len()).unwrap();
    let got = read(expected.cols, rows, &drawn(&expected)).screen();
    if let Some(found) = difference(&expected, &got) {
        panic!("{name}: {found}");
    }
}

/// The screens the brief names that no corpus function gives.
fn named_screens() -> Vec<(&'static str, Screen)> {
    let boxed = |fixture: BoxFixture| {
        let (rows, cursor) = fixture.rows();
        screen(fixture.cols, rows, Some(cursor))
    };
    let pill = Style {
        fg: Color::Index(231),
        bg: Color::Index(237),
        ..Style::default()
    };
    let dialog: Vec<String> = crate::survey::PROMPT
        .iter()
        .map(|&r| r.to_owned())
        .collect();
    vec![
        ("an empty box", boxed(BoxFixture::default())),
        (
            "a wide draft",
            boxed(BoxFixture {
                lines: vec!["\u{65e5}\u{672c}\u{8a9e}".to_owned()],
                ..BoxFixture::default()
            }),
        ),
        ("a permission prompt", screen_of(&dialog)),
        ("a task list", screen_of(&task_screen(&dialog, 40, true))),
        ("a nudge", screen_of(&nudge())),
        (
            "a pill",
            screen(
                80,
                vec![spans(&[
                    ("  ", Style::default()),
                    (" Jump to bottom ", pill),
                ])],
                None,
            ),
        ),
        (
            "wide, combined and joined characters",
            screen_of(&[
                "\u{65e5}\u{672c}\u{8a9e}",
                "e\u{301}",
                "\u{1f469}\u{200d}\u{1f4bb}",
                "\u{23f5}\u{23f5}",
                "\u{276f}\u{a0}",
            ]),
        ),
    ]
}

#[test]
fn pos_the_adapter_and_the_fixture_builder_give_the_same_screen() {
    let mut agreed = 0;
    for (name, fixture) in named_screens() {
        agree(name, &fixture);
        agreed += 1;
    }
    // A question, a preview step, a plan, "Switch model?" and the survey are in these.
    let corpora = [
        ("dialog", crate::dialog::corpus_screens()),
        ("survey", crate::survey::corpus_screens()),
        ("draft", crate::draft::corpus_screens()),
        ("turn", crate::turn::corpus_screens()),
        ("marks", crate::marks::corpus_screens()),
    ];
    for (name, screens) in corpora {
        for (at, fixture) in screens.iter().enumerate() {
            agree(&format!("{name} {at}"), fixture);
            agreed += 1;
        }
    }
    // A corpus function that lost its screens would pass with nothing to compare.
    assert!(agreed >= 31, "{agreed} screens");
}

#[test]
fn neg_a_difference_is_found_and_named_by_its_cell() {
    let a = screen(40, vec![row("ab")], None);
    let b = screen(40, vec![row("ac")], None);
    let found = difference(&a, &b).unwrap();
    assert!(found.starts_with("row 0, column 1: \"b\""), "{found}");
    assert!(difference(&a, &a).is_none());
}

#[test]
fn pos_a_wide_cells_second_half_has_its_leads_style() {
    let shown = read(40, 10, "\x1b[41m\u{65e5}".as_bytes()).screen();
    let cells = shown.rows[0].cells();
    assert_eq!((cells[0].wide, cells[1].wide), (Wide::Lead, Wide::Rest));
    assert_eq!(cells[0].style.bg, Color::Index(1));
    assert_eq!(cells[1].style, cells[0].style);
    assert_eq!(cells[1].text, "");
}

#[test]
fn pos_alt_cursor_and_paste_mode_are_told() {
    let term = read(40, 10, b"\x1b[?1049h\x1b[?25l\x1b[?2004h\x1b[3;5H");
    let shown = term.screen();
    assert!(shown.alt);
    assert_eq!((shown.cursor.col, shown.cursor.row), (4, 2));
    assert!(!shown.cursor.visible);
    assert!(term.bracketed_paste());
}

#[test]
fn pos_alt_is_true_only_on_the_alternate_screen() {
    assert!(read(80, 24, b"\x1b[?1049h").screen().alt);
    for bytes in [&b""[..], b"hello", b"\x1b[?1049h\x1b[?1049l"] {
        assert!(!read(80, 24, bytes).screen().alt, "{bytes:?}");
    }
    assert!(!read(80, 24, b"").bracketed_paste());
}

#[test]
fn pos_the_cursor_after_a_full_row_stands_past_the_last_column() {
    let shown = read(40, 10, "x".repeat(40).as_bytes()).screen();
    assert_eq!((shown.cursor.col, shown.cursor.row), (40, 0));
}

#[test]
fn pos_a_resize_keeps_the_new_size() {
    let mut term = read(120, 40, "\x1b[40;1Hkept\x1b[40;110H\u{65e5}".as_bytes());
    for (cols, rows) in [(120, 40), (80, 24), (200, 60)] {
        let size = Size::new(cols, rows).unwrap();
        term.resize(size);
        let shown = term.screen();
        assert_eq!(term.size(), size);
        assert_eq!((shown.cols, shown.rows.len()), (cols, usize::from(rows)));
        assert!(
            shown
                .rows
                .iter()
                .all(|r| r.cells().len() == usize::from(cols))
        );
        // A shrink drops rows above the cursor's, so what stays is in the cursor's row.
        let kept = shown.rows.iter().any(|r| {
            let start = r.cells()[..4].iter().map(|c| c.text.as_str());
            start.collect::<String>() == "kept"
        });
        assert!(kept, "{cols} x {rows}");
    }
    // The terminal itself has the new size, not only the screen that is read from it.
    term.feed(b"\x1b[50;190Hx");
    assert_eq!(term.screen().rows[49].cells()[189].text, "x");
}

#[test]
fn neg_a_query_changes_nothing_on_the_screen() {
    let mut term = read(80, 24, b"\x1b[31mhello\x1b[0m\x1b[5;7H");
    let before = term.screen();
    for query in [
        &b"\x1b[c"[..],
        b"\x1b[>c",
        b"\x1b[6n",
        b"\x1b[21t",
        b"\x1b[>q",
        b"\x1b[?u",
        b"\x1bP$qm\x1b\\",
    ] {
        term.feed(query);
        assert_eq!(difference(&before, &term.screen()), None, "{query:?}");
    }
}

#[test]
fn neg_debug_of_a_term_prints_its_size_and_no_text() {
    let term = read(80, 24, b"s3cret");
    assert_eq!(format!("{term:?}"), "Term { cols: 80, rows: 24, .. }");
}

// The rows and styles of `test/mirror.test.js`, bytes in with CR LF for each `\n`.

/// The screen of 80 columns after these bytes.
fn mirror(bytes: &str) -> Screen {
    read(80, 24, bytes.replace('\n', "\r\n").as_bytes()).screen()
}

/// The written cells of a row as text and style, equal styles joined.
fn runs(screen: &Screen, at: usize) -> Vec<(String, Style)> {
    let mut out: Vec<(String, Style)> = Vec::new();
    for cell in screen.rows[at].cells() {
        if cell.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.1 == cell.style => last.0.push_str(&cell.text),
            _ => out.push((cell.text.clone(), cell.style)),
        }
    }
    out
}

fn run(text: &str, style: Style) -> (String, Style) {
    (text.to_owned(), style)
}

#[test]
fn pos_plain_text_splits_on_newlines() {
    let cases: [(&str, &[&str]); 4] = [
        ("a\nb\n", &["a", "b"]),
        ("a\n\nb", &["a", "", "b"]),
        ("", &[]),
        ("only", &["only"]),
    ];
    for (input, want) in cases {
        let mut all: Vec<&str> = want.to_vec();
        all.resize(24, "");
        assert_eq!(mirror(input).texts(), all, "{input:?}");
    }
}

#[test]
fn pos_sgr_bold_red_reset_and_spans_merge() {
    let shown = mirror("\x1b[1;31mred\x1b[1m bold\x1b[0m plain");
    let bold = Style {
        bold: true,
        fg: Color::Index(1),
        ..Style::default()
    };
    assert_eq!(
        runs(&shown, 0),
        [run("red bold", bold), run(" plain", Style::default())]
    );
}

#[test]
fn pos_every_whitelisted_attribute_and_its_reset() {
    let shown = mirror("\x1b[1;2;3;4mA\x1b[22mB\x1b[23mC\x1b[24mD\x1b[7mE\x1b[27mF");
    let off = Style::default();
    let under = Style {
        underline: true,
        ..off
    };
    let slanted = Style {
        italic: true,
        ..under
    };
    // 0.x had bold and dim at once; `vt100` holds one of the two, the last.
    let first = Style {
        dim: true,
        ..slanted
    };
    let reverse = Style {
        reverse: true,
        ..off
    };
    let styles: Vec<Style> = shown.rows[0].cells()[..6].iter().map(|c| c.style).collect();
    assert_eq!(styles, [first, slanted, under, off, reverse, off]);
}

#[test]
fn pos_sixteen_256_and_true_colours_and_their_resets() {
    let shown = mirror(
        "\x1b[34mA\x1b[92mB\x1b[44mC\x1b[105mD\x1b[38;5;208mE\x1b[48;2;10;20;30mF\
         \x1b[38;2;255;0;128mG\x1b[39;49mH",
    );
    let got: Vec<(Color, Color)> = shown.rows[0].cells()[..8]
        .iter()
        .map(|c| (c.style.fg, c.style.bg))
        .collect();
    let (i, none) = (Color::Index, Color::Default);
    let back = Color::Rgb(10, 20, 30);
    assert_eq!(
        got,
        [
            (i(4), none),
            (i(10), none),
            (i(10), i(4)),
            (i(10), i(13)),
            (i(208), i(13)),
            (i(208), back),
            (Color::Rgb(255, 0, 128), back),
            (none, none),
        ]
    );
}

#[test]
fn pos_an_empty_sgr_resets_and_a_style_carries_over_rows() {
    let shown = mirror("\x1b[1mA\nB\x1b[mC");
    let bold = Style {
        bold: true,
        ..Style::default()
    };
    assert_eq!(runs(&shown, 0), [run("A", bold)]);
    assert_eq!(
        runs(&shown, 1),
        [run("B", bold), run("C", Style::default())]
    );
}

#[test]
fn pos_underline_sub_parameters_and_other_colon_forms() {
    let shown = mirror("\x1b[4:3mA\x1b[4:0mB\x1b[38:5:9mC\x1b[58:5:1mD");
    let got: Vec<(&str, bool, Color)> = shown.rows[0].cells()[..4]
        .iter()
        .map(|c| (c.text.as_str(), c.style.underline, c.style.fg))
        .collect();
    let none = Color::Default;
    // Not the values of 0.x: `vt100` ignores `4:n` and reads `38:5:n` as a colour.
    assert_eq!(
        got,
        [
            ("A", false, none),
            ("B", false, none),
            ("C", false, Color::Index(9)),
            ("D", false, Color::Index(9)),
        ]
    );
}

#[test]
fn pos_non_ascii_text_and_emoji_pass_through() {
    let text = "h\u{e9}llo \u{65e5}\u{672c} \u{1f600}";
    assert_eq!(mirror(text).rows[0].text(), text);
}
