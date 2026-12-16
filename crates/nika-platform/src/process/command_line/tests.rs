//! Tests of the command line and the environment block of the Windows start, on every OS.
//!
//! The quoting is the rule of the Microsoft C runtime, which `std::env::args_os` follows too:
//! backslashes stand for themselves, except before a quote, where `2n + 1` of them give `n`
//! backslashes and a quote, and at the end of a quoted argument, where `2n` give `n`.

use std::io::ErrorKind;

use super::{command_line, env_block};

/// `text` as UTF-16.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The command line of `exe` and `args`, as text without its final NUL.
fn line(exe: &str, args: &[&str]) -> String {
    let args: Vec<Vec<u16>> = args.iter().map(|arg| wide(arg)).collect();
    let mut line = command_line(&wide(exe), &args).unwrap();
    assert_eq!(line.pop(), Some(0), "the line ends with a NUL");
    assert!(!line.contains(&0), "there is no other NUL");
    String::from_utf16(&line).unwrap()
}

/// The environment block of `vars`, as text with its NULs.
fn block(vars: &[(&str, &str)]) -> String {
    let vars: Vec<(Vec<u16>, Vec<u16>)> = vars
        .iter()
        .map(|(name, value)| (wide(name), wide(value)))
        .collect();
    String::from_utf16(&env_block(&vars).unwrap()).unwrap()
}

#[test]
fn pos_command_line_quotes_the_program_and_the_arguments_that_need_it() {
    assert_eq!(
        line(r"C:\Program Files\nika\nika.exe", &["_host"]),
        r#""C:\Program Files\nika\nika.exe" _host"#
    );
    assert_eq!(
        line(r"C:\n.exe", &["a b", "c\td", "", r"plain\path\"]),
        "\"C:\\n.exe\" \"a b\" \"c\td\" \"\" plain\\path\\"
    );
    assert_eq!(line("e", &[]), r#""e""#);
}

#[test]
fn pos_command_line_escapes_quotes_and_the_backslashes_before_them() {
    assert_eq!(line("e", &[r#"say "hi""#]), r#""e" "say \"hi\"""#);
    assert_eq!(line("e", &[r#"a\"b"#]), r#""e" "a\\\"b""#);
    assert_eq!(line("e", &[r"with space\"]), r#""e" "with space\\""#);
    assert_eq!(line("e", &[r"with space\\"]), r#""e" "with space\\\\""#);
}

#[test]
fn neg_command_line_refuses_a_nul_a_quote_in_the_program_and_a_batch_file() {
    let refused = |exe: &str, args: &[Vec<u16>]| {
        let error = command_line(&wide(exe), args).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{exe:?}");
    };
    refused("e", &[wide("a\0b")]);
    refused("e\0", &[]);
    refused(r#"e"x"#, &[]);
    // Windows runs a batch file through its shell, which reads the arguments once more (rule 3);
    // it drops trailing dots and spaces of a name first.
    for exe in [r"C:\x.bat", "X.CMD", "x.Bat. ", r"C:\a b\x.cmd.."] {
        refused(exe, &[]);
    }
}

#[test]
fn pos_env_block_is_sorted_by_name_ignoring_case_and_ends_with_two_nuls() {
    assert_eq!(
        block(&[("b", "2"), ("C", "x y=z"), ("A", "1"), ("Empty", "")]),
        "A=1\0b=2\0C=x y=z\0Empty=\0\0"
    );
}

#[test]
fn pos_env_block_of_no_variable_is_two_nuls() {
    assert_eq!(block(&[]), "\0\0");
}

#[test]
fn neg_env_block_refuses_a_nul_and_a_name_that_is_empty_or_holds_an_equals_sign() {
    for (name, value) in [
        ("", "v"),
        ("a=b", "v"),
        ("=C:", "v"),
        ("a\0", "v"),
        ("a", "v\0w"),
    ] {
        let error = env_block(&[(wide(name), wide(value))]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{name:?}={value:?}");
    }
}
