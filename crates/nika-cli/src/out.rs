//! The one module that prints. A line is made of fixed words, error kinds, validated ids and the
//! escaped, bounded text of the host, never of text the OS supplies. The only paths printed are
//! the folders the host lists for `nika projects list`.

use std::fmt;
use std::io::{self, Write};

use nika_kernel::json_out::to_ascii_safe_json;
use serde_json::Value;

use crate::exit;

/// The most characters of the host's text that are printed.
const HOST_TEXT_MAX: usize = 200;

/// Writes `line` to stderr, after the program's name.
pub(crate) fn error(line: fmt::Arguments<'_>) {
    error_line(format_args!("nika: {line}"));
}

/// Writes `line` to stderr as it is: for a line that names the program itself.
pub(crate) fn error_line(line: fmt::Arguments<'_>) {
    // Nothing more can be done when stderr cannot be written.
    let _ = writeln!(io::stderr().lock(), "{line}");
}

/// Writes `v` as JSON that is safe for a terminal, and a newline. Every JSON `nika` prints goes
/// through here.
///
/// # Errors
///
/// The error of `w`.
pub(crate) fn print_json(w: &mut dyn Write, v: &Value) -> io::Result<()> {
    writeln!(w, "{}", to_ascii_safe_json(v))
}

/// Writes `v` as [`print_json`] does, on one line: for a program that reads a line.
///
/// # Errors
///
/// The error of `w`.
pub(crate) fn print_json_line(w: &mut dyn Write, v: &Value) -> io::Result<()> {
    // Every newline of the text is between two tokens: a string has its own written as `\n`.
    let line: String = to_ascii_safe_json(v).lines().map(str::trim_start).collect();
    writeln!(w, "{line}")
}

/// Writes to stdout what `write` writes, and returns the exit code.
pub(crate) fn stdout(write: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> u8 {
    write_to(&mut io::stdout().lock(), write)
}

/// Runs `write` on `w`, flushes it and returns the exit code.
fn write_to(w: &mut dyn Write, write: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> u8 {
    match write(w).and_then(|()| w.flush()) {
        Ok(()) => exit::OK,
        Err(e) => {
            error(format_args!("cannot write the output: {}", e.kind()));
            exit::RUNTIME
        }
    }
}

/// `text`, which holds words of the host, made safe to print: escaped by [`escape`], then cut to
/// at most [`HOST_TEXT_MAX`] characters. A text that was cut ends in `…`.
pub(crate) fn host_text(text: &str) -> String {
    let text = escape(text);
    if text.chars().nth(HOST_TEXT_MAX).is_none() {
        return text;
    }
    let mut cut: String = text.chars().take(HOST_TEXT_MAX - 1).collect();
    cut.push('…');
    cut
}

/// `text` with every control and format character written as its escape (`\n`, `\u{202e}`), so it
/// can neither drive a terminal nor change how a line reads. Quotes and backslashes stay.
fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        if is_control_or_format(c) {
            safe.extend(c.escape_default());
        } else {
            safe.push(c);
        }
    }
    safe
}

/// A control character (Unicode's Cc), a format character (Cf: the bidi controls, the zero-width
/// characters and their like) or a line or paragraph separator (Zl, Zp).
fn is_control_or_format(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{600}'..='\u{605}'
                | '\u{61c}'
                | '\u{6dd}'
                | '\u{70f}'
                | '\u{890}'..='\u{891}'
                | '\u{8e2}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{110bd}'
                | '\u{110cd}'
                | '\u{13430}'..='\u{1343f}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0001}'
                | '\u{e0020}'..='\u{e007f}'
        )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A stream whose reader is gone.
    struct Gone;

    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }

    fn json_text(value: &Value) -> Vec<u8> {
        let mut bytes = Vec::new();
        print_json(&mut bytes, value).unwrap();
        bytes
    }

    #[test]
    fn pos_json_is_printed_in_the_2_space_form_with_a_newline() {
        assert_eq!(
            json_text(&json!({"agents": []})),
            b"{\n  \"agents\": []\n}\n"
        );
    }

    #[test]
    fn neg_n6_status_json_output_escapes_c1() {
        let bytes = json_text(&json!({"n": "a\u{85}b"}));
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.contains("a\\u0085b"), "{text}");
        assert!(!bytes.windows(2).any(|pair| pair == [0xC2, 0x85]), "{text}");
    }

    #[test]
    fn pos_what_is_written_exits_0() {
        let mut bytes = Vec::new();
        let code = write_to(&mut bytes, |w| w.write_all(b"text\n"));
        assert_eq!((code, bytes), (0, b"text\n".to_vec()));
    }

    #[test]
    fn neg_output_that_cannot_be_written_exits_1() {
        assert_eq!(write_to(&mut Gone, |w| w.write_all(b"text\n")), 1);
    }

    #[test]
    fn pos_short_host_text_is_printed_whole() {
        for text in [String::new(), "conflict".to_owned(), "é".repeat(200)] {
            assert_eq!(host_text(&text), text);
        }
    }

    #[test]
    fn neg_host_text_escapes_control_and_format_characters() {
        // C0, DEL, C1, a newline, then the format characters and separators that reorder, hide
        // or break a line.
        let raw = "\u{1b}\u{7f}\u{9b}\n\u{ad}\u{61c}\u{200b}\u{2028}\u{202e}\u{2066}\u{feff}";
        assert_eq!(
            host_text(raw),
            r"\u{1b}\u{7f}\u{9b}\n\u{ad}\u{61c}\u{200b}\u{2028}\u{202e}\u{2066}\u{feff}"
        );
    }

    #[test]
    fn pos_host_text_keeps_quotes_backslashes_and_letters_of_any_script() {
        let text = "can't read \"a.txt\" \\ é e\u{301} 中 \u{a0}\u{202f}";
        assert_eq!(host_text(text), text);
    }

    #[test]
    fn neg_long_host_reason_is_cut_to_200_chars() {
        let error = nika_kernel::client::ClientError::Remote(nika_kernel::error::ErrorBody {
            code: nika_kernel::error::ErrorCode::Conflict,
            // Two bytes to a character: a cut must not split one.
            reason: Some("é".repeat(5_000)),
            detail: None,
        });
        let full = error.to_string();
        let cut = host_text(&full);
        assert_eq!(cut.chars().count(), 200, "{cut}");
        assert!(cut.starts_with("the host refused: conflict (é"), "{cut}");
        assert!(cut.ends_with("é…"), "{cut}");
        let one_over = "a".repeat(201);
        assert_eq!(host_text(&one_over), format!("{}…", "a".repeat(199)));
    }
}
