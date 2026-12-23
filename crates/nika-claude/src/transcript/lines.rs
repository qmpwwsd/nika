//! A window of a JSON Lines file as the objects its lines hold.

use serde_json::{Map, Value};

/// One object per line of `bytes`. A blank line, a line that is no JSON object and one nested
/// deeper than the parser goes are skipped. `cut_start` drops the first line and `cut_end` the
/// last, for a window that starts or ends inside the file.
pub(crate) fn objects(bytes: &[u8], cut_start: bool, cut_end: bool) -> Vec<Map<String, Value>> {
    let mut lines = bytes.split(|&byte| byte == b'\n');
    if cut_start {
        lines.next();
    }
    if cut_end {
        lines.next_back();
    }
    lines.filter_map(object).collect()
}

/// The object `line` holds. Claude writes a lone surrogate escape when it cuts a text inside an
/// emoji, and the parser refuses it, so such a line is parsed a second time without it.
pub(crate) fn object(line: &[u8]) -> Option<Map<String, Value>> {
    serde_json::from_slice(line)
        .ok()
        .or_else(|| serde_json::from_slice(&without_lone_surrogates(line)?).ok())
}

/// `line` with each lone surrogate escape written as `\ufffd`, which has the same length; `None`
/// when it has none. A backslash stands only in a JSON string, so no other state is needed.
fn without_lone_surrogates(line: &[u8]) -> Option<Vec<u8>> {
    let mut fixed: Option<Vec<u8>> = None;
    let mut at = 0;
    while let Some(rest) = line.get(at..).filter(|rest| !rest.is_empty()) {
        at += match (rest.first(), surrogate(rest)) {
            (Some(b'\\'), Some(0xd800..=0xdbff))
                if matches!(rest.get(6..).and_then(surrogate), Some(0xdc00..=0xdfff)) =>
            {
                12
            }
            (_, Some(_)) => {
                let out = fixed.get_or_insert_with(|| line.to_vec());
                if let Some(digits) = out.get_mut(at + 2..at + 6) {
                    digits.copy_from_slice(b"fffd");
                }
                6
            }
            // Any other escape is two bytes, so `\\u` stays a backslash and a `u`.
            (Some(b'\\'), None) => 2,
            _ => 1,
        };
    }
    fixed
}

/// The code of the surrogate escape at the start of `bytes`.
fn surrogate(bytes: &[u8]) -> Option<u16> {
    let digits = bytes.strip_prefix(b"\\u")?.get(..4)?;
    if !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let code = u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
    (0xd800..=0xdfff).contains(&code).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text of the key `a` of `line`.
    fn a(line: &[u8]) -> Option<String> {
        object(line)?.get("a")?.as_str().map(str::to_owned)
    }

    #[test]
    fn pos_a_lone_surrogate_becomes_the_replacement_character() {
        for (line, text) in [
            (&br#"{"a":"x\ud83d y"}"#[..], "x\u{fffd} y"),
            (br#"{"a":"x\ude00 y"}"#, "x\u{fffd} y"),
            (br#"{"a":"end \uD83D"}"#, "end \u{fffd}"),
            (br#"{"a":"\ud83d\ud83d\ude00"}"#, "\u{fffd}\u{1f600}"),
            (br#"{"a":"\ude00\ud83d"}"#, "\u{fffd}\u{fffd}"),
            (br#"{"a":"\ud83d\n\\\ud83d"}"#, "\u{fffd}\n\\\u{fffd}"),
        ] {
            assert_eq!(a(line).as_deref(), Some(text), "{line:?}");
        }
    }

    #[test]
    fn pos_a_pair_and_an_escaped_backslash_stay() {
        for (line, text) in [
            (&br#"{"a":"\ud83d\ude00"}"#[..], "\u{1f600}"),
            (br#"{"a":"\\ud83d"}"#, "\\ud83d"),
            // The first parse fails on the lone one, so the rewrite has to leave the others.
            (
                br#"{"a":"\\ud83d \ud83d\ude00 \ud83d"}"#,
                "\\ud83d \u{1f600} \u{fffd}",
            ),
        ] {
            assert_eq!(a(line).as_deref(), Some(text), "{line:?}");
        }
    }

    #[test]
    fn neg_a_line_that_is_broken_anyway_gives_nothing() {
        for line in [
            &br#"{"a":"\ud83d"#[..],
            br#"{"a":"\ud8"}"#,
            br#"["\ud83d"]"#,
            br"\",
            br"\ud83d",
            b"",
        ] {
            assert_eq!(object(line), None, "{line:?}");
        }
    }

    #[test]
    fn pos_the_lines_of_a_tail_keep_one_with_a_lone_surrogate() {
        let tail = br#"cut off
{"a":"\ud83d"}
{"a":"b"}
"#;
        let lines = objects(tail, true, false);
        let texts: Vec<_> = lines.iter().filter_map(|line| line["a"].as_str()).collect();
        assert_eq!(texts, ["\u{fffd}", "b"]);
    }
}
