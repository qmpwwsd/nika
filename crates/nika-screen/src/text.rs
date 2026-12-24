//! Text helpers the screen readers share: no-break spaces, cell widths, sigs and the bypass word.
//!
//! The bypass rules are those of `mentionsBypass` in `src/mode.js` of 0.x. `std` has no NFKC, so
//! `folded` lists by hand the characters that fold to a letter of `bypass` (decision D-32). Cell
//! widths are those of `unicode-width`, which `vt100` uses too.

use std::fmt::Write as _;

use sha2::{Digest, Sha256};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

/// `text` with each no-break space (U+00A0) turned into a space.
pub(crate) fn plain(text: &str) -> String {
    text.replace('\u{a0}', " ")
}

/// A character of JavaScript's `\s`, which `trim` removes too: Unicode white space without
/// U+0085, and U+FEFF.
pub(crate) fn js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// `text` as a dialog row is matched: no-break spaces read as spaces, and trimmed.
pub(crate) fn trimmed(text: &str) -> String {
    plain(text).trim_matches(js_space).to_owned()
}

/// Whether JavaScript's `.` matches every character of `text`: no line terminator in it.
pub(crate) fn one_line(text: &str) -> bool {
    !text.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
}

/// The terminal cells of one character, counted as the terminal model (`vt100`) counts them: 0
/// for combining and zero-width marks, 2 for CJK and emoji, else 1. A control character, which
/// the model never puts in a cell, counts as 1.
pub(crate) fn cell_width(c: char) -> usize {
    c.width().map_or(1, |cells| cells.min(2))
}

/// The bytes from which a cell of `vt100` takes no further mark.
const FULL_CELL: usize = 18;

/// The terminal cells of a text. As `vt100` does, U+FE0F measures the character before it with
/// all its zero-width marks, and widens it when that is over one cell, as for an emoji that
/// needs the selector to show as one.
pub(crate) fn width(text: &str) -> usize {
    // The last character that has cells, its marks, and the cells of the two.
    let mut cluster = String::new();
    let mut taken = 0;
    let mut cells = 0;
    for c in text.chars() {
        let own = cell_width(c);
        if own > 0 {
            cluster.clear();
            cluster.push(c);
            taken = own;
            cells += own;
        } else if !cluster.is_empty() && cluster.len() < FULL_CELL {
            cluster.push(c);
            if c == '\u{fe0f}' {
                let now = cluster.width().min(2);
                cells += now.saturating_sub(taken);
                taken = taken.max(now);
            }
        }
    }
    cells
}

/// The first 16 hex digits of the sha256 of `bytes`.
pub(crate) fn sig16(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest
        .iter()
        .take(8)
        .fold(String::with_capacity(16), |mut out, byte| {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// Whether `text` holds the word `bypass`: only its letters count, after folding, so case,
/// width, spacing, punctuation and invisible characters cannot hide it.
pub(crate) fn mentions_bypass(text: &str) -> bool {
    text.chars()
        .map(folded)
        .collect::<String>()
        .contains("bypass")
}

/// The lower-case letters, one text each.
const LETTERS: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z",
];

/// The lower-case letter at `index` of a run of the alphabet that may repeat.
fn letter(index: u32) -> &'static str {
    let at = usize::try_from(index % 26).unwrap_or_default();
    LETTERS.get(at).copied().unwrap_or_default()
}

/// The ASCII letters one character stands for, in lower case, or "" for one that goes.
fn folded(c: char) -> &'static str {
    let code = u32::from(c);
    match c {
        'a'..='z' => letter(code - 0x61),
        'A'..='Z' => letter(code - 0x41),
        '\u{ff21}'..='\u{ff3a}' => letter(code - 0xff21),
        '\u{ff41}'..='\u{ff5a}' => letter(code - 0xff41),
        '\u{24b6}'..='\u{24cf}' => letter(code - 0x24b6),
        '\u{24d0}'..='\u{24e9}' => letter(code - 0x24d0),
        // The unassigned holes of the mathematical letters, before the block itself.
        '\u{1d455}' | '\u{1d49d}' | '\u{1d4a0}' | '\u{1d4a1}' | '\u{1d4a3}' | '\u{1d4a4}'
        | '\u{1d4a7}' | '\u{1d4a8}' | '\u{1d4ad}' | '\u{1d4ba}' | '\u{1d4bc}' | '\u{1d4c4}'
        | '\u{1d506}' | '\u{1d50b}' | '\u{1d50c}' | '\u{1d515}' | '\u{1d51d}' | '\u{1d53a}'
        | '\u{1d53f}' | '\u{1d545}' | '\u{1d547}' | '\u{1d548}' | '\u{1d549}' | '\u{1d551}' => "",
        // Upper and lower case in turn, 26 each.
        '\u{1d400}'..='\u{1d6a3}' => letter(code - 0x1d400),
        // A Roman numeral stays as no letter, so it splits the word, as in 0.x.
        '\u{2160}'..='\u{217f}' => "#",
        _ => compatible(c),
    }
}

/// The letters of the other characters that NFKC turns into a piece of `bypass`, or that overlap
/// its start or its end.
fn compatible(c: char) -> &'static str {
    match c {
        '\u{aa}' | '\u{1d2c}' | '\u{1d43}' | '\u{2090}' | '\u{249c}' | '\u{1ccd6}'
        | '\u{1f110}' | '\u{1f130}' => "a",
        '\u{17f}' | '\u{2e2}' | '\u{209b}' | '\u{2120}' | '\u{24ae}' | '\u{33db}' | '\u{33dc}'
        | '\u{a7f1}' | '\u{fb05}' | '\u{fb06}' | '\u{1cce8}' | '\u{1f122}' | '\u{1f12a}'
        | '\u{1f142}' | '\u{1f14c}' => "s",
        '\u{2b8}' | '\u{209e}' | '\u{24b4}' | '\u{1ccee}' | '\u{1f128}' | '\u{1f148}' => "y",
        '\u{1d2e}' | '\u{1d47}' | '\u{212c}' | '\u{249d}' | '\u{3385}' | '\u{3386}'
        | '\u{3387}' | '\u{33c8}' | '\u{33d4}' | '\u{33dd}' | '\u{1ccd7}' | '\u{1f111}'
        | '\u{1f131}' => "b",
        '\u{1d3e}' | '\u{1d56}' | '\u{209a}' | '\u{2119}' | '\u{24ab}' | '\u{1cce5}'
        | '\u{1f11f}' | '\u{1f13f}' => "p",
        '\u{2101}' => "as",
        '\u{3380}' | '\u{33a9}' => "pa",
        '\u{1f14d}' => "ss",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::{cell_width, folded, mentions_bypass, plain, sig16, width};

    #[test]
    fn pos_plain_turns_no_break_spaces_into_spaces() {
        assert_eq!(plain("\u{276f}\u{a0}hi\u{a0}"), "\u{276f} hi ");
    }

    #[test]
    fn pos_width_counts_terminal_cells() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("\u{276f} 1. x"), 6);
        assert_eq!(width("\u{65e5}\u{672c}"), 4);
        assert_eq!(width("e\u{301}"), 1);
        assert_eq!(width("a\u{200b}b"), 2);
        assert_eq!(width("\u{1f600}"), 2);
    }

    #[test]
    fn neg_an_empty_text_has_no_width_and_a_rule_row_is_one_cell_each() {
        assert_eq!(width(""), 0);
        assert_eq!(width(&"\u{2500}".repeat(120)), 120);
    }

    #[test]
    fn pos_cell_width_knows_the_edges_of_its_ranges() {
        for (c, w) in [
            ('\u{2ff}', 1),
            ('\u{300}', 0),
            ('\u{303f}', 1),
            // Unassigned: one cell, as the terminal model shows it (ruled 2026-12-24).
            ('\u{3040}', 1),
        ] {
            assert_eq!(cell_width(c), w, "{:x}", u32::from(c));
        }
    }

    #[test]
    fn pos_sig16_is_the_first_16_hex() {
        assert_eq!(sig16(b"text\nprompt\nhello"), "e5bce2174bd2b7aa");
    }

    #[test]
    fn pos_bypass_is_found_in_every_folded_form() {
        for t in [
            "bypass",
            "ByPass permissions",
            "b-y p a s s",
            "\u{ff42}\u{ff59}\u{ff50}\u{ff41}\u{ff53}\u{ff53}",
            "\u{1d41b}\u{1d432}\u{1d429}\u{1d41a}\u{1d42c}\u{1d42c}",
            "\u{24d1}\u{24e8}\u{24df}\u{24d0}\u{24e2}\u{24e2}",
        ] {
            assert!(mentions_bypass(t), "{t}");
        }
    }

    #[test]
    fn pos_bypass_is_found_in_every_form_0x_finds() {
        for t in [
            "\u{1d47}\u{2b8}\u{1d56}\u{1d43}\u{2e2}\u{2e2}",
            "\u{249d}\u{24b4}\u{24ab}\u{249c}\u{24ae}\u{24ae}",
            "\u{1f131}\u{1f148}\u{1f13f}\u{1f130}\u{1f142}\u{1f142}",
            "by\u{33a9}ss",
            "by\u{345}pass",
            "by\u{5b0}pass",
            "by\u{93e}pass",
            "\u{3385}ypass",
            "bypas\u{fb06}",
        ] {
            assert!(mentions_bypass(t), "{t}");
        }
    }

    #[test]
    fn pos_the_0x_cases_are_bypass() {
        for t in [
            "bypass",
            "Yes, and BYPASS permissions",
            "b-y-p-a-s-s",
            "b y p a s s",
            "\u{ff42}\u{ff59}\u{ff50}\u{ff41}\u{ff53}\u{ff53} mode",
            "by\u{200b}pass",
            "by\u{ad}pass",
            "BYPASS_permissions",
        ] {
            assert!(mentions_bypass(t), "{t}");
        }
    }

    #[test]
    fn neg_the_0x_cases_are_not_bypass() {
        for t in [
            "",
            "Yes",
            "Do you want to proceed?",
            "allow edits for this session",
            "by pas",
        ] {
            assert!(!mentions_bypass(t), "{t}");
        }
    }

    #[test]
    fn neg_other_words_are_not_bypass() {
        for t in [
            "",
            "by pas",
            "pass by",
            "accept edits",
            "by\u{2160}pass",
            "byp\u{e1}ss",
        ] {
            assert!(!mentions_bypass(t), "{t}");
        }
    }

    #[test]
    fn pos_each_code_point_of_the_table_folds_to_its_letters() {
        let table: [(&str, &[u32]); 8] = [
            (
                "a",
                &[
                    0xAA, 0x1D2C, 0x1D43, 0x2090, 0x249C, 0x1CCD6, 0x1F110, 0x1F130,
                ],
            ),
            (
                "s",
                &[
                    0x17F, 0x2E2, 0x209B, 0x2120, 0x24AE, 0x33DB, 0x33DC, 0xA7F1, 0xFB05, 0xFB06,
                    0x1CCE8, 0x1F122, 0x1F12A, 0x1F142, 0x1F14C,
                ],
            ),
            ("y", &[0x2B8, 0x209E, 0x24B4, 0x1CCEE, 0x1F128, 0x1F148]),
            (
                "b",
                &[
                    0x1D2E, 0x1D47, 0x212C, 0x249D, 0x3385, 0x3386, 0x3387, 0x33C8, 0x33D4, 0x33DD,
                    0x1CCD7, 0x1F111, 0x1F131,
                ],
            ),
            (
                "p",
                &[
                    0x1D3E, 0x1D56, 0x209A, 0x2119, 0x24AB, 0x1CCE5, 0x1F11F, 0x1F13F,
                ],
            ),
            ("as", &[0x2101]),
            ("pa", &[0x3380, 0x33A9]),
            ("ss", &[0x1F14D]),
        ];
        let mut seen = std::collections::HashSet::new();
        for (letters, codes) in table {
            for &code in codes {
                assert!(seen.insert(code), "{code:x} twice");
                let c = char::from_u32(code).unwrap();
                assert_eq!(folded(c), letters, "{code:x}");
            }
        }
        assert_eq!(seen.len(), 54);
    }

    #[test]
    fn neg_the_holes_of_the_mathematical_block_go() {
        let holes: [u32; 24] = [
            0x1D455, 0x1D49D, 0x1D4A0, 0x1D4A1, 0x1D4A3, 0x1D4A4, 0x1D4A7, 0x1D4A8, 0x1D4AD,
            0x1D4BA, 0x1D4BC, 0x1D4C4, 0x1D506, 0x1D50B, 0x1D50C, 0x1D515, 0x1D51D, 0x1D53A,
            0x1D53F, 0x1D545, 0x1D547, 0x1D548, 0x1D549, 0x1D551,
        ];
        for code in holes {
            let c = char::from_u32(code).unwrap();
            assert_eq!(folded(c), "", "{code:x}");
            assert!(mentions_bypass(&format!("by{c}pass")), "{code:x}");
        }
    }

    #[test]
    fn pos_the_folded_ranges_start_and_end_on_their_letters() {
        for (c, letter) in [
            ('\u{ff21}', "a"),
            ('\u{ff3a}', "z"),
            ('\u{ff41}', "a"),
            ('\u{ff5a}', "z"),
            ('\u{24b6}', "a"),
            ('\u{24cf}', "z"),
            ('\u{24d0}', "a"),
            ('\u{24e9}', "z"),
            ('\u{1d400}', "a"),
            ('\u{1d6a3}', "z"),
        ] {
            assert_eq!(folded(c), letter, "{:x}", u32::from(c));
        }
    }
}
