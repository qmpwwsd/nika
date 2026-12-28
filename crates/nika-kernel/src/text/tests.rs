use super::*;

/// The limits these tests cut at; each caller of `clean` and `clean_block` names its own.
const CLEAN_MAX: usize = 500;
const CLEAN_BLOCK_MAX: usize = 32_768;
const ESC: char = '\u{1b}';
const BEL: char = '\u{7}';

#[test]
fn pos_clean_block_keeps_newlines_and_tabs_and_normalises_cr() {
    assert_eq!(
        clean_block("a\n\tb\r\nc\rd  \n\n", CLEAN_BLOCK_MAX).as_deref(),
        Some("a\n\tb\nc\nd")
    );
    assert_eq!(
        clean_block("  indented\nstays", CLEAN_BLOCK_MAX).as_deref(),
        Some("  indented\nstays")
    );
}

#[test]
fn pos_clean_flattens_what_clean_block_keeps() {
    assert_eq!(clean("a\n\tb", CLEAN_MAX).as_deref(), Some("a b"));
}

#[test]
fn pos_cut_to_max_chars() {
    assert_eq!(clean_block("abcdef", 3).as_deref(), Some("abc"));
    assert_eq!(clean_block("ab\ncd", 4).as_deref(), Some("ab\nc"));
    // counts chars, never splits a pair
    assert_eq!(
        clean("\u{1F600}\u{1F600}x", 1).as_deref(),
        Some("\u{1F600}")
    );
}

#[test]
fn neg_hostile_code_points_become_a_space() {
    for cp in [
        0x00, 0x07, 0x08, 0x0b, 0x0c, 0x1b, 0x7f, 0x80, 0x9b, 0x9f, 0x061c, 0x200b, 0x200f, 0x202a,
        0x202e, 0x2066, 0x2069,
    ] {
        let s = format!("a{}b", char::from_u32(cp).unwrap());
        assert_eq!(
            clean_block(&s, CLEAN_BLOCK_MAX).as_deref(),
            Some("a b"),
            "U+{cp:04x}"
        );
    }
    assert_eq!(
        clean_block(&format!("{ESC}[31mred{ESC}[0m"), CLEAN_BLOCK_MAX).as_deref(),
        Some("red")
    );
}

#[test]
fn neg_the_old_format_characters_are_dropped() {
    for c in '\u{206a}'..='\u{206f}' {
        assert!(is_unsafe(c), "{c:?}");
        let s = format!("a{c}b");
        assert_eq!(
            clean_block(&s, CLEAN_BLOCK_MAX).as_deref(),
            Some("a b"),
            "{c:?}"
        );
    }
}

#[test]
fn neg_blank_gives_none() {
    for s in ["", "   ", "\n\t\n", "\u{0}\u{1b}"] {
        assert_eq!(clean_block(s, CLEAN_BLOCK_MAX), None);
        assert_eq!(clean(s, CLEAN_MAX), None);
    }
}

#[test]
fn pos_csi_osc_and_two_char_escapes_are_removed_whole() {
    assert_eq!(
        clean(&format!("{ESC}[2mCompacted{ESC}[22m"), CLEAN_MAX).as_deref(),
        Some("Compacted")
    );
    assert_eq!(
        clean(&format!("a{ESC}[?25lb{ESC}[2Kc{ESC}[38;5;12md"), CLEAN_MAX).as_deref(),
        Some("abcd")
    );
    assert_eq!(
        clean(
            &format!("{ESC}]8;;https://example.invalid/x{BEL}link text{ESC}]8;;{BEL}"),
            CLEAN_MAX
        )
        .as_deref(),
        Some("link text")
    );
    assert_eq!(
        clean(&format!("{ESC}]0;window title{ESC}\\after"), CLEAN_MAX).as_deref(),
        Some("after")
    );
    assert_eq!(
        clean_block(
            &format!("{ESC}]8;;https://example.invalid/x{ESC}\\two\nlines{ESC}]8;;{ESC}\\"),
            CLEAN_BLOCK_MAX
        )
        .as_deref(),
        Some("two\nlines")
    );
    assert_eq!(
        clean(&format!("a{ESC}Mb{ESC}^c{ESC}\\d"), CLEAN_MAX).as_deref(),
        Some("abcd")
    );
}

#[test]
fn neg_escape_look_alikes_without_esc_stay() {
    assert_eq!(
        clean("[2mCompacted[22m", CLEAN_MAX).as_deref(),
        Some("[2mCompacted[22m")
    );
    assert_eq!(
        clean_block("see ]8;;x and [31mred", CLEAN_BLOCK_MAX).as_deref(),
        Some("see ]8;;x and [31mred")
    );
}

#[test]
fn neg_cut_off_sequences_never_leave_esc() {
    for t in [
        format!("text{ESC}[31"),
        format!("text{ESC}]0;title"),
        format!("text{ESC}"),
        format!("{ESC}{ESC}[0mtext"),
    ] {
        assert!(
            !clean(&t, CLEAN_MAX).unwrap_or_default().contains(ESC),
            "{t:?}"
        );
        assert!(
            !clean_block(&t, CLEAN_BLOCK_MAX)
                .unwrap_or_default()
                .contains(ESC),
            "{t:?}"
        );
    }
    assert_eq!(clean(&format!("{ESC}]0;title"), CLEAN_MAX), None);
}

#[test]
fn neg_100_kb_of_unterminated_prefixes_is_linear() {
    let osc = format!("{ESC}]8;;").repeat(20_000);
    assert_eq!(
        clean(&format!("{osc}{BEL} tail"), CLEAN_MAX).as_deref(),
        Some("tail")
    );
    assert_eq!(
        clean_block(&format!("{osc}{BEL} tail"), CLEAN_BLOCK_MAX).as_deref(),
        Some(" tail")
    );
    let csi = format!("{ESC}[").repeat(50_000);
    assert_eq!(
        clean(&format!("{csi}\n tail"), CLEAN_MAX).as_deref(),
        Some("tail")
    );
    assert_eq!(
        clean_block(&format!("{csi}\n tail"), CLEAN_BLOCK_MAX).as_deref(),
        Some("\n tail")
    );
}

#[test]
fn pos_home_tilde() {
    assert_eq!(home_tilde("/h/work/my demo", "/h"), "~/work/my demo");
    assert_eq!(home_tilde(r"C:\h\work", r"C:\h"), r"~\work");
}

#[test]
fn neg_home_tilde_leaves_home_siblings_and_empty_home() {
    for p in ["/h", "/hx/a", "/other/a"] {
        assert_eq!(home_tilde(p, "/h"), p);
    }
    assert_eq!(home_tilde("/h/a", ""), "/h/a");
}

#[test]
fn pos_display_path_cleans_then_shortens() {
    assert_eq!(
        display_path("/h/a\u{1b}[31m  b", "/h").as_deref(),
        Some("~/a b")
    );
}

#[test]
fn neg_display_path_of_nothing_is_none_and_siblings_stay() {
    assert_eq!(display_path("\u{200b}", "/h"), None);
    assert_eq!(display_path("/hx/a", "/h").as_deref(), Some("/hx/a"));
}
