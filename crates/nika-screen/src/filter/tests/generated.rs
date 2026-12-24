//! Cuts anywhere, `App` over `Attach`, and streams from a generator with a fixed seed. The
//! keep-list checker here is written apart from the filter.

use super::super::{Filter, Profile};
use super::{CONTROLS, DROPPED, MODE_LISTS, MODES, MOUSE, PROFILES, kept, run_bytes};

/// The pieces of the fuzz case in `test/mirror.test.js`, in its order.
#[rustfmt::skip]
const JS_PIECES: [&str; 40] = [
    "\x1b", "[", "]", "P", "_", "^", "X", "\\", "\x07", "\n", "\r", "m", ";", ":", "0", "1", "5",
    "7", "38", "48", "2", "255", "256", "?", ">", " ", "a", "Z", "\u{9b}", "\u{9d}", "\u{9c}",
    "\u{90}", "\x7f", "\u{202e}", "\0", "\u{e9}", "\u{1f600}", "52", "H", "J",
];

#[rustfmt::skip]
const PIECES: [&[u8]; 49] = [
    b"\x1b", b"[", b"]", b"P", b"_", b"^", b"X", b"\\", b"\x07", b"\n", b"\r", b"m", b";", b":",
    b"0", b"1", b"5", b"7", b"38", b"48", b"58", b"2", b"255", b"?", b">", b" ", b"a", b"Z",
    b"(", b"B", b"q", b"h", b"l", b"25", b"1003", b"2026", b"\x18", b"\x7f", b"\0", b"J", b"H",
    b"b",
    "\u{9b}".as_bytes(), "\u{9c}".as_bytes(), "\u{202e}".as_bytes(), "\u{e9}".as_bytes(),
    "\u{1f600}".as_bytes(), b"\xf0\x9f", b"\xff",
];

/// A stream of each kind of sequence, wide text and emoji, at least 2 KiB long.
#[rustfmt::skip]
pub(crate) fn mix() -> Vec<u8> {
    let mut list = kept();
    list.extend(MODES.iter().flat_map(|mode| ['h', 'l'].map(|last| format!("\x1b[?{mode}{last}"))));
    list.extend(DROPPED.iter().chain(&MODE_LISTS).map(|seq| (*seq).to_owned()));
    list.extend(CONTROLS.iter().map(|&(seq, _)| seq.to_owned()));
    list.extend(
        [
            "\x1b_x\x18", "\x1b^y\x1a", "\x1b[1;58;2;3;4;7;31m", "\x1b[58;5;1;m",
            "\x1b[38;5;58m", "\x1b[4:3;38:5:9m", "\x1b[25?h", "\x1b#8", "\u{9b}31m",
            "\u{202e}\u{200b}", "\u{65e5}\u{672c}\u{8a9e}", "\u{1f469}\u{200d}\u{1f4bb}",
            "\x1b[65535b", "\x1b[401;7b", "\u{2060}\u{feff}", "\u{1f3f4}\u{e0067}\u{e007f}",
        ]
        .map(str::to_owned),
    );
    let mut bytes = Vec::new();
    while bytes.len() < 2048 {
        for item in &list {
            bytes.extend_from_slice(item.as_bytes());
            bytes.extend_from_slice(b"ab\xff");
        }
    }
    bytes
}

/// Streams of the pieces, from a fixed seed.
fn streams() -> Vec<Vec<u8>> {
    let mut seed = 0x2545_f491_u32;
    let mut next = move |n: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        usize::try_from(seed >> 16).unwrap() % n
    };
    (0..2000)
        .map(|_| {
            let mut bytes = Vec::new();
            for _ in 0..=next(120) {
                // Half of the pieces follow an introducer, so that sequences form.
                if next(6) == 0 {
                    bytes.extend_from_slice(b"\x1b[");
                }
                bytes.extend_from_slice(PIECES[next(PIECES.len())]);
            }
            bytes
        })
        .collect()
}

/// The items of the generated SGR lists: the colour selectors and values that the removal of the
/// underline colour depends on.
const SGR_ITEMS: [&str; 8] = ["38", "48", "58", "5", "2", "9", "58:5:1", "5:3"];

/// SGR lists of 8 to 25 items, from a fixed seed.
fn sgr_lists() -> Vec<Vec<u8>> {
    let mut seed = 0x0b5e_55ed_u32;
    let mut next = move |n: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        usize::try_from(seed >> 16).unwrap() % n
    };
    (0..5_000)
        .map(|_| {
            let items: Vec<&str> = (0..8 + next(18))
                .map(|_| SGR_ITEMS[next(SGR_ITEMS.len())])
                .collect();
            format!("\x1b[{}m", items.join(";")).into_bytes()
        })
        .collect()
}

/// The fuzz case of `test/mirror.test.js`: its pieces, its generator and its 400 runs. JS draws
/// one more number per run for `cols`, which keeps the two streams equal.
#[test]
fn neg_the_fuzz_of_mirror_gives_only_the_keep_list() {
    let mut seed = 0x2545_f491_u32;
    let mut rnd = move |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        usize::try_from(seed % n).unwrap()
    };
    for _ in 0..400 {
        let pieces = rnd(120) + 1;
        let input: String = (0..pieces).map(|_| JS_PIECES[rnd(40)]).collect();
        rnd(120);
        let out = run_bytes(Profile::Attach, input.as_bytes());
        check(Profile::Attach, &out);
        assert_eq!(run_bytes(Profile::Attach, out.as_bytes()), out, "{input:?}");
    }
}

#[test]
fn pos_any_cut_gives_the_same_output() {
    let input = mix();
    for profile in PROFILES {
        let whole = run_bytes(profile, &input).into_bytes();
        let mut filter = Filter::new(profile);
        let single: Vec<u8> = input
            .iter()
            .flat_map(|byte| filter.feed(&[*byte]))
            .collect();
        assert_eq!(single, whole);
        for cut in 0..=input.len() {
            let (first, second) = input.split_at(cut);
            let mut filter = Filter::new(profile);
            let mut out = filter.feed(first);
            assert!(std::str::from_utf8(&out).is_ok(), "cut {cut}");
            out.extend(filter.feed(second));
            assert_eq!(out, whole, "cut {cut}");
        }
    }
}

#[test]
fn pos_the_app_filter_over_the_attach_output_equals_the_app_filter() {
    // A list where a colour selector is followed by underline colours with and without `:`.
    let list = b"\x1b[38;58:2::1:2:3;2;;38;5;58:2::1:2:3;5m".to_vec();
    for input in sgr_lists()
        .into_iter()
        .chain(streams())
        .chain([mix(), list])
    {
        let attach = run_bytes(Profile::Attach, &input);
        assert_eq!(
            run_bytes(Profile::App, attach.as_bytes()),
            run_bytes(Profile::App, &input),
            "{input:?}"
        );
    }
}

#[test]
fn neg_generated_streams_give_only_the_keep_list_and_filtering_again_changes_nothing() {
    let mut sequences = 0;
    for input in streams() {
        for profile in PROFILES {
            let out = run_bytes(profile, &input);
            sequences += check(profile, &out);
            assert_eq!(run_bytes(profile, out.as_bytes()), out, "{input:?}");
        }
    }
    assert!(
        sequences > 1000,
        "the generator forms sequences: {sequences}"
    );
}

/// Panics on any byte of `out` that the keep-list does not name; gives the sequences it saw.
fn check(profile: Profile, out: &str) -> usize {
    let mut chars = out.chars();
    let mut sequences = 0;
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            let shown = matches!(c, '\x08' | '\t' | '\n' | '\r' | ' '..='~')
                || (c > '\u{9f}'
                    && !matches!(c, '\u{fffd}' | '\u{61c}' | '\u{200b}' | '\u{200c}' | '\u{200e}'
                        | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}' | '\u{2066}'..='\u{2069}'
                        | '\u{feff}' | '\u{e0000}'..='\u{e007f}'));
            assert!(shown, "{c:?} in {out:?}");
            continue;
        }
        sequences += 1;
        match chars.next() {
            Some('7' | '8' | 'D' | 'E' | 'M' | '=' | '>') => {}
            Some('(' | ')') => assert!(matches!(chars.next(), Some('0' | 'A' | 'B')), "{out:?}"),
            Some('[') => {
                let mut body = String::new();
                let last = loop {
                    match chars.next() {
                        Some(c @ '@'..='~') => break c,
                        Some(c @ ' '..='?') => body.push(c),
                        other => panic_at(other, out),
                    }
                };
                check_csi(profile, &body, last, out);
            }
            other => panic_at(other, out),
        }
    }
    sequences
}

fn check_csi(profile: Profile, body: &str, last: char, out: &str) {
    let ok = if let Some(params) = body.strip_prefix('?') {
        match last {
            'K' => digits(params, ";"),
            'J' => erase(params),
            'h' | 'l' => params.split(';').all(|mode| {
                mode.parse::<u16>().is_ok_and(|mode| {
                    MODES.contains(&mode) && (profile == Profile::Attach || !MOUSE.contains(&mode))
                })
            }),
            _ => false,
        }
    } else if let Some(params) = body.strip_suffix(' ') {
        last == 'q' && digits(params, ";")
    } else {
        match last {
            'm' => digits(body, ";:"),
            'J' => erase(body),
            // A count: the first parameter is at most one row.
            '@' | 'L' | 'M' | 'P' | 'S' | 'T' | 'X' | 'b' => {
                let count = body.split(';').next().unwrap_or("");
                digits(body, ";")
                    && (count.is_empty() || count.parse::<u16>().is_ok_and(|n| n <= 400))
            }
            _ => "ABCDEFGHIKZ`adefrsu".contains(last) && digits(body, ";"),
        }
    };
    assert!(ok, "CSI {body:?} {last:?} in {out:?}");
}

/// No parameter, or one with the value 0, 1 or 2.
fn erase(param: &str) -> bool {
    param.is_empty() || param.parse::<u16>().is_ok_and(|value| value <= 2)
}

fn digits(params: &str, separators: &str) -> bool {
    params
        .chars()
        .all(|c| c.is_ascii_digit() || separators.contains(c))
}

fn panic_at(found: Option<char>, out: &str) -> ! {
    unreachable!("{found:?} in a sequence of {out:?}")
}
