//! Hostile streams for the terminal model (S14): named entries, and streams from a generator
//! with a fixed seed.

/// One thing that happens to a terminal.
pub(super) enum Step {
    Feed(Vec<u8>),
    Resize(u16, u16),
}

/// A stream, and the size of the screen that reads it first.
pub(super) struct Entry {
    pub(super) name: String,
    pub(super) cols: u16,
    pub(super) rows: u16,
    pub(super) steps: Vec<Step>,
}

fn entry(name: &str, cols: u16, rows: u16, steps: Vec<Step>) -> Entry {
    Entry {
        name: name.to_owned(),
        cols,
        rows,
        steps,
    }
}

fn fed(name: &str, bytes: impl Into<Vec<u8>>) -> Entry {
    entry(name, 80, 24, vec![Step::Feed(bytes.into())])
}

/// Each final that the filter keeps, with a count at and far over `u16`.
fn huge_counts() -> Vec<u8> {
    use std::fmt::Write as _;

    let plain = "@ABCDEFGHIJKLMPSTXZ`abdefmrsu".chars().map(|f| ("", f));
    let private = "JKhl".chars().map(|f| ("?", f));
    let cursor = [(" ", 'q')].into_iter();
    let mut out = String::from("seed\x1b[5;5H");
    for (mark, last) in plain.chain(private).chain(cursor) {
        for count in ["65535", "99999999999"] {
            let (prefix, middle) = if mark == "?" { (mark, "") } else { ("", mark) };
            let _ = write!(out, "x\x1b[{prefix}{count}{middle}{last}y");
        }
    }
    out.into_bytes()
}

/// A wide character in every column of a 41 x 41 screen, the last column included.
fn wide_everywhere() -> Vec<u8> {
    (1..=41)
        .flat_map(|col| format!("\x1b[{col};{col}H\u{65e5}\x1b[1;{col}H\u{672c}").into_bytes())
        .collect()
}

/// The named entries.
pub(super) fn named() -> Vec<Entry> {
    let mut marks = b"a".to_vec();
    marks.extend("\u{301}".repeat(5_000).into_bytes());
    let parameters = "1;".repeat(10_000);
    let unended = |start: &str| format!("{start}{}", "A".repeat(1 << 20));
    let resized = vec![
        Step::Feed("\x1b[24;80H\u{65e5}x".into()),
        Step::Resize(40, 10),
        Step::Feed(b"y".to_vec()),
        Step::Resize(400, 200),
        Step::Feed(b"z".to_vec()),
    ];
    let repeat = "\x1b[1;40H\u{65e5}\x1b[65535b\x1b[2;41H\u{672c}\x1b[65535b";
    vec![
        fed("5000 combining marks in one cell", marks),
        fed("huge counts in each kept final", huge_counts()),
        fed(
            "10000 parameters",
            format!("\x1b[{parameters}m\x1b[{parameters}Hx"),
        ),
        entry(
            "repeat after a wide character",
            41,
            24,
            vec![Step::Feed(repeat.into())],
        ),
        fed(
            "a region with top over bottom",
            "\x1b[10;3rhello\n\n\x1b[24;1H\n\nbye",
        ),
        fed(
            "origin mode with cursor moves",
            "\x1b[?6h\x1b[3;10r\x1b[1;1Ha\x1b[99Bb\x1b[99Ac\x1b[99;99Hd\x1b[?6l",
        ),
        entry("resized with the cursor at the end", 80, 24, resized),
        fed("1 MiB of ESC", vec![0x1b; 1 << 20]),
        fed("an unended DCS of 1 MiB", unended("\x1bP")),
        fed("an unended OSC of 1 MiB", unended("\x1b]0;")),
        entry(
            "wide in every column",
            41,
            41,
            vec![Step::Feed(wide_everywhere())],
        ),
        fed(
            "65535 lines in and out",
            "a\nb\x1b[1;1H\x1b[65535L\x1b[65535M",
        ),
    ]
}

/// The pieces of the generated streams.
#[rustfmt::skip]
const PIECES: [&str; 44] = [
    "\x1b[", "\x1b", ";", "0", "1", "2", "5", "41", "200", "65535", "?", "H", "J", "K", "L", "M",
    "P", "S", "T", "X", "@", "b", "d", "m", "r", "s", "u", "h", "l", "1049", "6", "\x1b7",
    "\x1b8", "\x1bM", "\r", "\n", "\t", "\x08", "text", " ", "\u{65e5}", "\u{301}", "\u{fe0f}",
    "\u{26a0}",
];

/// 500 streams of 4 KiB from the pieces, each with a resize in the middle.
pub(super) fn generated() -> impl Iterator<Item = Entry> {
    let mut state = 0x6e69_6b61_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state >> 32).unwrap()
    };
    (0..500).map(move |at| {
        let mut half = |limit: usize| {
            let mut bytes = Vec::new();
            while bytes.len() < limit {
                bytes.extend_from_slice(PIECES[next() % PIECES.len()].as_bytes());
            }
            bytes
        };
        let first = half(2048);
        let second = half(2048);
        let sizes = [(40, 10), (41, 41), (120, 40), (400, 200)];
        let (cols, rows) = sizes[at % sizes.len()];
        let steps = vec![
            Step::Feed(first),
            Step::Resize(cols, rows),
            Step::Feed(second),
        ];
        entry(&format!("generated {at}"), 80, 24, steps)
    })
}
