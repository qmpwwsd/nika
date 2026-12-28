//! The hostile cases of `parseCapture` in `test/mirror.test.js` (describe "hostile input (T9)"):
//! the same inputs, checked as `Attach` output. The fuzz case is in `generated`.

use super::super::Profile;
use super::run;

fn attach(input: &str) -> String {
    run(Profile::Attach, input)
}

#[test]
fn neg_osc_52_clipboard_writes_are_dropped() {
    assert_eq!(
        attach("a\x1b]52;c;SGVsbG8=\x07b\x1b]52;c;AAAA\x1b\\c"),
        "abc"
    );
}

#[test]
fn neg_osc_8_hyperlinks_are_dropped_and_the_link_text_stays() {
    let input = "\x1b]8;;http://example.invalid/x\x1b\\link text\x1b]8;;\x1b\\ after";
    assert_eq!(attach(input), "link text after");
}

#[test]
fn neg_titles_and_strings_are_dropped() {
    let input = "1\x1b]0;title\x072\x1b]0;t2\u{9c}3\x1bP1;2|payload\x1b\\4\x1b_apc\x1b\\5\x1b^pm\x1b\\6\x1bXsos\x1b\\7";
    assert_eq!(attach(input), "124567");
}

#[test]
fn neg_of_cursor_erase_mode_and_private_csi_only_the_kept_ones_pass() {
    let input = "\x1b[2J\x1b[H\x1b[10;20Hx\x1b[?1049h\x1b[5A\x1b[K\x1b[?25l\x1b[1;24r\x1b[>c\x1b[6nz\x1b[ q";
    let out = "\x1b[2J\x1b[H\x1b[10;20Hx\x1b[?1049h\x1b[5A\x1b[K\x1b[?25l\x1b[1;24rz\x1b[ q";
    assert_eq!(attach(input), out);
}

#[test]
fn neg_of_other_escapes_only_the_kept_ones_pass() {
    let input = "a\x1b(Bb\x1b=c\x1b7d\x1bce\x1b\\f\x1b#8g";
    assert_eq!(attach(input), "a\x1b(Bb\x1b=c\x1b7defg");
}

#[test]
fn neg_a_truncated_escape_at_the_end_is_dropped() {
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
        assert_eq!(attach(&format!("abc{tail}")), "abc", "{tail:?}");
    }
}

#[test]
fn neg_an_unended_string_swallows_all_that_follows() {
    assert_eq!(attach("a\x1b]52;c;AAAA\nsecond\x1bP1|x\nthird"), "a");
}

#[test]
fn neg_an_unfinished_csi_does_not_eat_the_next_escape() {
    assert_eq!(attach("a\x1b[12\nb\x1b[1\x1b[31mc"), "a\n\x1b[12b\x1b[31mc");
    assert_eq!(attach("a\x1b[1\x1b[31mc"), "a\x1b[31mc");
}

#[test]
fn neg_c1_controls_are_dropped_and_start_nothing() {
    let input = "\u{9b}31mred\u{9b}1mnot bold\u{9d}0;title\x07\u{90}x";
    assert_eq!(attach(input), "31mred1mnot bold0;titlex");
    for c in '\u{80}'..='\u{9f}' {
        assert_eq!(attach(&format!("a{c}b")), "ab", "{c:?}");
    }
}

#[test]
fn neg_the_old_format_characters_are_dropped() {
    for c in '\u{206a}'..='\u{206f}' {
        assert_eq!(attach(&format!("a{c}b")), "ab", "{c:?}");
    }
}

#[test]
fn neg_c0_controls_del_and_bidi_controls_are_dropped() {
    let noise = "\0\x07\x08\t\r\x0b\x0c\x0e\x0f\x18\x1a\x7f\u{61c}\u{200e}\u{200f}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}";
    assert_eq!(
        attach(&format!("a{noise}b{noise}\nc")),
        "a\x08\t\rb\x08\t\r\nc"
    );
}

#[test]
fn neg_of_the_sgr_outside_the_whitelist_only_the_underline_colour_goes() {
    let before = "\x1b[5mA\x1b[8mB\x1b[9mC\x1b[53mD\x1b[10mE\x1b[21mF";
    let after = "G\x1b[38;5;300mH\x1b[38;2;1;2mI\x1b[48;9mJ\x1b[999mK";
    assert_eq!(
        attach(&format!("{before}\x1b[58;5;1m{after}")),
        format!("{before}{after}")
    );
}

#[test]
fn neg_a_malformed_extended_colour_passes_unchanged() {
    let input = "\x1b[38;9;1mA\x1b[1mB";
    assert_eq!(attach(input), input);
}

#[test]
fn neg_sgr_with_intermediates_or_private_markers_is_dropped() {
    assert_eq!(attach("\x1b[?1mA\x1b[1 mB\x1b[>4;2mC\x1b[<1mD"), "ABCD");
}

#[test]
fn neg_html_is_text_and_passes_unchanged() {
    let input = "<img src=x onerror=alert(1)>";
    assert_eq!(attach(input), input);
}
