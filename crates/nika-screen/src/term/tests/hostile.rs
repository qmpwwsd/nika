//! S14, the hostile streams, and the screens of the 15 hostile cases of `mirror` (the third
//! column of the table of Task 3: a `Term` fed with the `Attach` output).

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::read;
use crate::screen::{Row, Screen, Size, Style};
use crate::term::Term;
use crate::term::corpus::{Entry, Step, generated, named};
use crate::{Filter, Profile};

/// The screen of an 80 x 24 terminal after the `Attach` output of `input`.
fn mirrored(input: &str) -> Screen {
    read(80, 24, &Filter::new(Profile::Attach).feed(input.as_bytes())).screen()
}

/// The rows of `input`'s screen, without the empty ones at the end.
fn lines(input: &str) -> Vec<String> {
    let mut texts = mirrored(input).texts();
    while texts.last().is_some_and(String::is_empty) {
        texts.pop();
    }
    texts
}

fn plain(screen: &Screen) -> bool {
    let cells = screen.rows.iter().flat_map(Row::cells);
    cells.into_iter().all(|cell| cell.style == Style::default())
}

#[test]
fn neg_osc_strings_and_titles_show_only_the_text_around_them() {
    let clipboard = "a\x1b]52;c;SGVsbG8=\x07b\x1b]52;c;AAAA\x1b\\c";
    assert_eq!(lines(clipboard), ["abc"]);
    let link = "\x1b]8;;http://example.invalid/x\x1b\\link text\x1b]8;;\x1b\\ after";
    assert_eq!(lines(link), ["link text after"]);
    let titles = "1\x1b]0;title\x072\x1b]0;t2\u{9c}3\x1bP1;2|payload\x1b\\4\x1b_apc\x1b\\5\
                  \x1b^pm\x1b\\6\x1bXsos\x1b\\7";
    assert_eq!(lines(titles), ["124567"]);
    assert_eq!(lines("a\x1b]52;c;AAAA\nsecond\x1bP1|x\nthird"), ["a"]);
}

#[test]
fn neg_of_the_cursor_and_mode_sequences_only_z_is_left_on_the_screen() {
    let input = "\x1b[2J\x1b[H\x1b[10;20Hx\x1b[?1049h\x1b[5A\x1b[K\x1b[?25l\x1b[1;24r\x1b[>c\
                 \x1b[6nz\x1b[ q";
    let shown = mirrored(input);
    let text: String = shown.texts().concat();
    assert_eq!(text.trim(), "z");
    assert!(shown.alt);
}

#[test]
fn neg_other_and_truncated_escapes_leave_the_text() {
    assert_eq!(
        lines("a\x1b(Bb\x1b=c\x1b7d\x1bce\x1b\\f\x1b#8g"),
        ["abcdefg"]
    );
    for tail in [
        "\x1b",
        "\x1b[",
        "\x1b[3",
        "\x1b[38;5",
        "\x1b]",
        "\x1b]52;c;AAA",
        "\x1bP",
        "\x1bP1;2|x",
        "\x1b(",
    ] {
        assert_eq!(lines(&format!("abc{tail}")), ["abc"], "{tail:?}");
    }
    let repeated = format!(" {}c", "a".repeat(12));
    assert_eq!(
        lines("a\x1b[12\nb\x1b[1\x1b[31mc"),
        ["a".to_owned(), repeated]
    );
}

#[test]
fn neg_c1_c0_del_and_bidi_controls_leave_no_cell() {
    let input = "\u{9b}31mred\u{9b}1mnot bold\u{9d}0;title\x07\u{90}x";
    assert_eq!(lines(input), ["31mred1mnot bold0;titlex"]);
    for c in '\u{80}'..='\u{9f}' {
        assert_eq!(lines(&format!("a{c}b")), ["ab"], "{c:?}");
    }
    let noise = "\0\x07\x08\t\r\x0b\x0c\x0e\x0f\x18\x1a\x7f\u{61c}\u{200e}\u{200f}\u{202a}\
                 \u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}";
    assert_eq!(lines(&format!("a{noise}b{noise}\nc")), ["b", "c"]);
}

#[test]
fn neg_sgr_outside_the_whitelist_gives_default_cells() {
    let before = "\x1b[5mA\x1b[8mB\x1b[9mC\x1b[53mD\x1b[10mE\x1b[21mF";
    let after = "G\x1b[38;5;300mH\x1b[38;2;1;2mI\x1b[48;9mJ\x1b[999mK";
    let shown = mirrored(&format!("{before}\x1b[58;5;1m{after}"));
    assert_eq!(shown.rows[0].text(), "ABCDEFGHIJK");
    assert!(plain(&shown));
    let marked = mirrored("\x1b[?1mA\x1b[1 mB\x1b[>4;2mC\x1b[<1mD");
    assert_eq!(marked.rows[0].text(), "ABCD");
    assert!(plain(&marked));
}

#[test]
fn neg_a_malformed_extended_colour_and_html_stay_text() {
    let shown = mirrored("\x1b[38;9;1mA\x1b[1mB");
    let cells = shown.rows[0].cells();
    assert_eq!(shown.rows[0].text(), "AB");
    assert_eq!((cells[0].style.bold, cells[1].style.bold), (false, true));
    let html = "<img src=x onerror=alert(1)>";
    assert_eq!(lines(html), [html]);
}

#[test]
fn neg_no_cell_of_a_fuzzed_screen_holds_a_control() {
    // The pieces and generator of the fuzz case in `test/mirror.test.js`.
    #[rustfmt::skip]
    let pieces = [
        "\x1b", "[", "]", "P", "_", "^", "X", "\\", "\x07", "\n", "\r", "m", ";", ":", "0", "1",
        "5", "7", "38", "48", "2", "255", "256", "?", ">", " ", "a", "Z", "\u{9b}", "\u{9d}",
        "\u{9c}", "\u{90}", "\x7f", "\u{202e}", "\0", "\u{e9}", "\u{1f600}", "52", "H", "J",
    ];
    let mut seed = 0x2545_f491_u32;
    let mut next = move |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        usize::try_from(seed % n).unwrap()
    };
    for _ in 0..400 {
        let count = next(120) + 1;
        let input: String = (0..count).map(|_| pieces[next(40)]).collect();
        next(120);
        let shown = mirrored(&input);
        assert_eq!(shown.rows.len(), 24);
        for row in &shown.rows {
            assert_eq!(row.cells().len(), 80);
            let text = row.cells().iter().flat_map(|cell| cell.text.chars());
            assert!(text.into_iter().all(|c| !c.is_control()), "{input:?}");
        }
    }
}

/// Runs one entry, through the filter or raw. Panics of `vt100` go up to the caller.
fn run(entry: &Entry, filtered: bool) {
    let mut term = Term::new(Size::new(entry.cols, entry.rows).unwrap());
    let mut filter = Filter::new(Profile::Attach);
    for step in &entry.steps {
        match step {
            Step::Feed(bytes) if filtered => term.feed(&filter.feed(bytes)),
            Step::Feed(bytes) => term.feed(bytes),
            Step::Resize(cols, rows) => term.resize(Size::new(*cols, *rows).unwrap()),
        }
    }
    // `screen` builds its rows from `Term::size`, so the size that `vt100` has is asked here.
    let size = (term.size().rows(), term.size().cols());
    let (rows, cols) = term.parser.screen().size();
    assert_eq!((rows.get(), cols.get()), size, "{}", entry.name);
    for profile in [Profile::Attach, Profile::App] {
        assert!(!term.repaint(profile, true).is_empty(), "{}", entry.name);
    }
    let shown = term.screen();
    assert_eq!(
        shown.rows.len(),
        usize::from(term.size().rows()),
        "{}",
        entry.name
    );
    let cols = usize::from(term.size().cols());
    assert!(
        shown.rows.iter().all(|row| row.cells().len() == cols),
        "{}",
        entry.name
    );
}

/// A panic of `vt100` is a finding that the host's guard makes safe, so the test names it and
/// goes on; a panic of nika's own code is a bug. A stream that does not end makes this test hang.
#[test]
fn neg_s14_the_hostile_corpus_ends_in_a_screen_or_a_caught_panic() {
    let mut panicked = Vec::new();
    for entry in named().into_iter().chain(generated()) {
        for filtered in [true, false] {
            if catch_unwind(AssertUnwindSafe(|| run(&entry, filtered))).is_err() {
                panicked.push(format!("{}, filtered: {filtered}", entry.name));
            }
        }
    }
    assert!(panicked.is_empty(), "{panicked:#?}");
}

#[test]
fn pos_a_terminal_that_grows_after_scrolling_puts_blank_rows_on_top() {
    let mut term = read(80, 10, &"line\r\n".repeat(15).into_bytes());
    term.feed(b"end");
    term.resize(Size::new(80, 14).unwrap());
    let texts = term.screen().texts();
    assert_eq!(texts.iter().position(|row| !row.is_empty()), Some(4));
    assert_eq!(texts[13], "end");
    assert_eq!(term.screen().cursor.row, 13);
}
