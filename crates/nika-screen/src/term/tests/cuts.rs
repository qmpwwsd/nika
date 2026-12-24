//! The filter and the model together: dropped sequences (S9, D-40b) and cuts anywhere.

use std::fmt::Write as _;

use super::{difference, read};
use crate::filter::tests::{DROPPED, mix};
use crate::term::Term;
use crate::{Filter, Profile};

/// A session that draws between each of the dropped sequences.
fn script() -> Vec<u8> {
    let mut out = String::new();
    for (at, seq) in DROPPED.iter().enumerate() {
        let _ = write!(out, "\x1b[3{}mrow {at}{seq} ", at % 8);
        out.push_str("\x1b[?1003h\x1b[?1006h\u{65e5}\r\n");
    }
    out.into_bytes()
}

#[test]
fn pos_s9_the_screen_matches_after_the_filter() {
    let attach = Filter::new(Profile::Attach).feed(&script());
    let app = Filter::new(Profile::App).feed(&attach);
    assert_ne!(app, attach);
    let (seen, viewed) = (read(80, 60, &attach), read(80, 60, &app));
    assert_eq!(difference(&seen.screen(), &viewed.screen()), None);
    assert!(
        seen.screen()
            .texts()
            .iter()
            .any(|row| row.starts_with("row 44"))
    );
}

#[test]
fn pos_any_cut_gives_the_same_screen() {
    let input = mix();
    let fed = |parts: &mut dyn Iterator<Item = &[u8]>| {
        let mut filter = Filter::new(Profile::Attach);
        let mut term: Term = read(80, 24, b"");
        for part in parts {
            term.feed(&filter.feed(part));
        }
        term.screen()
    };
    let whole = fed(&mut [input.as_slice()].into_iter());
    assert!(whole.texts().iter().any(|row| !row.is_empty()));
    let single = fed(&mut input.chunks(1));
    assert_eq!(difference(&whole, &single), None, "byte by byte");
    for cut in 0..=input.len() {
        let (first, second) = input.split_at(cut);
        let got = fed(&mut [first, second].into_iter());
        assert_eq!(difference(&whole, &got), None, "cut {cut}");
    }
}
