//! JSON for a terminal.
//!
//! A terminal obeys the C1 control characters U+0080 to U+009F (U+009B alone starts a control
//! sequence), and JSON has them raw inside a string. The printer escapes them, so a name or a
//! reason that holds one cannot reach the user's terminal as a command.

use std::fmt::Write as _;

use serde_json::Value;

/// `value` pretty-printed with 2 spaces, every U+0080 to U+009F written as `\u00xx` (lowercase
/// hex). Other characters, `é` for one, stay as they are.
///
/// The structure of pretty-printed JSON is ASCII, so each C1 character is inside a string or a
/// key, where `\u00xx` is the same character.
#[must_use]
pub fn to_ascii_safe_json(value: &Value) -> String {
    // `Value`'s alternate `Display` is its pretty form (2 spaces) and cannot fail.
    let pretty = format!("{value:#}");
    let mut out = String::with_capacity(pretty.len());
    for c in pretty.chars() {
        if ('\u{80}'..='\u{9f}').contains(&c) {
            // Writing to a `String` never fails.
            let _ = write!(out, "\\u{:04x}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn neg_n6_status_json_escapes_c1_control_characters() {
        assert!(to_ascii_safe_json(&json!({"n": "a\u{85}b"})).contains("a\\u0085b"));
    }

    #[test]
    fn neg_n6_every_c1_character_is_escaped_in_lowercase_hex() {
        // U+009B is the one-character CSI a terminal obeys; U+009F ends the range.
        let text = to_ascii_safe_json(&json!(["\u{80}", "\u{9b}", "\u{9f}"]));
        assert!(text.contains(r#""\u0080""#), "{text}");
        assert!(text.contains(r#""\u009b""#), "{text}");
        assert!(text.contains(r#""\u009f""#), "{text}");
        assert!(text.chars().all(|c| !('\u{80}'..='\u{9f}').contains(&c)));
    }

    #[test]
    fn neg_n6_c1_characters_in_a_key_are_escaped_too() {
        let text = to_ascii_safe_json(&json!({"k\u{9b}": 1}));
        assert!(text.contains(r#""k\u009b""#), "{text}");
    }

    #[test]
    fn pos_escaped_text_reads_back_as_the_same_value() {
        let value = json!({"a\u{85}": ["x\u{9b}31m", "é", {"n": null, "t": true, "d": 1.5}]});
        let back: Value = serde_json::from_str(&to_ascii_safe_json(&value)).unwrap();
        assert_eq!(back, value);
    }

    #[test]
    fn pos_json_keeps_other_unicode_and_indents_by_2() {
        // Keys come out sorted; U+00A0 is just outside the C1 range and stays as it is.
        let text = to_ascii_safe_json(&json!({"name": "é", "gap": "a\u{a0}b", "k": [1]}));
        assert_eq!(
            text,
            "{\n  \"gap\": \"a\u{a0}b\",\n  \"k\": [\n    1\n  ],\n  \"name\": \"é\"\n}"
        );
        assert!(text.lines().nth(1).is_some_and(|l| l.starts_with("  \"")));
    }

    #[test]
    fn pos_json_has_no_trailing_newline_and_prints_scalars() {
        assert_eq!(to_ascii_safe_json(&json!({})), "{}");
        assert_eq!(to_ascii_safe_json(&json!(7)), "7");
        assert_eq!(to_ascii_safe_json(&json!("é")), "\"é\"");
        assert_eq!(to_ascii_safe_json(&json!({"a": 1})), "{\n  \"a\": 1\n}");
    }
}
