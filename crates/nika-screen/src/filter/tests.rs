//! The rules of the keep-list, one or more cases each. `hostile` ports the 0.x hostile cases,
//! `generated` covers cuts, both profiles and generated streams.

mod counts;
mod generated;
mod hostile;

use super::{Filter, Profile};
pub(crate) use generated::mix;

const PROFILES: [Profile; 2] = [Profile::Attach, Profile::App];
/// The modes that `Attach` keeps.
const MODES: [u16; 11] = [1, 25, 1000, 1002, 1003, 1004, 1005, 1006, 1049, 2004, 2026];
/// The modes that `App` drops too.
const MOUSE: [u16; 6] = [1000, 1002, 1003, 1004, 1005, 1006];

fn run(profile: Profile, input: &str) -> String {
    run_bytes(profile, input.as_bytes())
}

fn run_bytes(profile: Profile, input: &[u8]) -> String {
    String::from_utf8(Filter::new(profile).feed(input)).unwrap()
}

/// One input of each entry of the keep-list, without the mode lists.
fn kept() -> Vec<String> {
    let mut list: Vec<String> = ["h\u{e9}llo \u{65e5}\u{672c} \u{1f600}", "\u{200d}\u{fe0f}"]
        .iter()
        .map(|text| (*text).to_owned())
        .collect();
    list.extend(["\x08\t\n\r", "\x1b7\x1b8\x1bD\x1bE\x1bM\x1b=\x1b>"].map(str::to_owned));
    for set in ['(', ')'] {
        list.extend(['0', 'A', 'B'].map(|to| format!("\x1b{set}{to}")));
    }
    list.extend(
        "@ABCDEFGHIKLMPSTXZ`abdefmrsu"
            .chars()
            .map(|f| format!("\x1b[2{f}")),
    );
    for param in ["", "0", "1", "2"] {
        list.extend([format!("\x1b[{param}J"), format!("\x1b[?{param}J")]);
    }
    list.extend(
        [
            "\x1b[m",
            "\x1b[ q",
            "\x1b[4 q",
            "\x1b[?K",
            "\x1b[?1K",
            "\x1b[1;2H",
        ]
        .map(str::to_owned),
    );
    list
}

#[test]
fn pos_kept_sequences_pass_unchanged() {
    for seq in kept() {
        for profile in PROFILES {
            assert_eq!(run(profile, &seq), seq, "{seq:?}");
        }
    }
    for mode in MODES {
        for last in ['h', 'l'] {
            let seq = format!("\x1b[?{mode}{last}");
            assert_eq!(run(Profile::Attach, &seq), seq, "{seq:?}");
            let app = if MOUSE.contains(&mode) { "" } else { &seq };
            assert_eq!(run(Profile::App, &seq), app, "{seq:?}");
        }
    }
}

/// Inputs that leave no byte.
#[rustfmt::skip]
pub(crate) const DROPPED: [&str; 45] = [
    "\x1b]52;c;aGk=\x07", "\x1b]52;c;?\x1b\\", "\x1b]1337;File=:AAAA\x07",
    "\x1b]8;;https://example.test\x07", "\x1b]0;t\x07", "\x1bPq#0\x1b\\", "\x1bP$qm\x1b\\",
    "\x1b_x\x1b\\", "\x1b^x\x1b\\", "\x1bXx\x1b\\", "\x1b[c", "\x1b[>c", "\x1b[=c", "\x1b[6n",
    "\x1b[?6n", "\x1b[21t", "\x1b[8;50;100t", "\x1b[?2004$p", "\x1b[>q", "\x1b[>0q",
    "\x1b[?u", "\x1b[>1u", "\x1b[<u", "\x1b[>4;2m", "\x1b[?1m", "\x1b[!p", "\x1bc",
    "\x1b[?47h", "\x1b[?1001h", "\x1b[?1015h", "\x1b[3J", "\x1b[?3J", "\x1b[2;3J", "\x1b*0",
    "\x1b+0", "\x1b[1:2H", "\x1b[58;5;1m", "\x1b[58:5:1m", "\x1bPa\x07b\x1b\\", "\u{202e}",
    "\u{2066}", "\u{200b}", "\x05", "\x07", "\x0e",
];

/// Sequences with a control byte inside, and what of them comes out.
const CONTROLS: [(&str, &str); 7] = [
    ("\x1b[\x05m", "\x1b[m"),
    ("\x1b[3\x071m", "\x1b[31m"),
    ("\x1b[1\n2H", "\n\x1b[12H"),
    ("\x1b[\x7f1m", "\x1b[1m"),
    ("\x1b(\x05B", "\x1b(B"),
    ("\x1b[1\x18m", "m"),
    ("\x1b[6\x05n", ""),
];

/// Mode lists, of which `App` keeps a part.
const MODE_LISTS: [&str; 4] = [
    "\x1b[?25;1003;2004h",
    "\x1b[?1003;1006h",
    "\x1b[?47;25;;1001l",
    "\x1b[?h",
];

#[test]
fn neg_s9_each_dropped_sequence_leaves_no_byte() {
    for seq in DROPPED {
        assert_eq!(run(Profile::Attach, &format!("a{seq}b")), "ab", "{seq:?}");
    }
}

#[test]
fn neg_a_control_byte_inside_a_sequence_never_passes_with_it() {
    for (seq, out) in CONTROLS {
        assert_eq!(run(Profile::Attach, seq), out, "{seq:?}");
    }
}

#[test]
fn neg_a_prefix_or_a_parameter_out_of_place_drops_the_sequence() {
    for seq in [
        "\x1b[25?h",
        "\x1b[1 1q",
        "\x1b[??25h",
        "\x1b[1  q",
        "\x1b[? q",
        "\x1b( B",
    ] {
        assert_eq!(run(Profile::Attach, &format!("a{seq}b")), "ab", "{seq:?}");
    }
    assert_eq!(run(Profile::Attach, "\x1b[25?\nhx"), "\nx");
}

#[test]
fn neg_can_sub_and_bel_end_only_what_they_end() {
    assert_eq!(run(Profile::Attach, "\x1b]0;t\x18ok"), "ok");
    assert_eq!(run(Profile::Attach, "\x1bPt\x1aok"), "ok");
    assert_eq!(run(Profile::Attach, "\x1b]0;t\x07ok"), "ok");
    for start in ["\x1bP1;2|", "\x1b_", "\x1b^", "\x1bX"] {
        assert_eq!(
            run(Profile::Attach, &format!("{start}t\x07no\n")),
            "",
            "{start:?}"
        );
    }
    assert_eq!(run(Profile::Attach, "\x1b\x18a\x1b(\x1ab"), "ab");
}

#[test]
fn neg_a_csi_over_a_limit_is_dropped_to_its_final_byte() {
    let params = |n: usize| format!("\x1b[{}m", vec!["1"; n].join(";"));
    assert_eq!(run(Profile::Attach, &params(32)), params(32));
    assert_eq!(run(Profile::Attach, &format!("a{}b", params(33))), "ab");
    let colons = format!("\x1b[{}m", vec!["1"; 33].join(":"));
    assert_eq!(run(Profile::Attach, &format!("a{colons}b")), "ab");
    let long = |bytes: usize| format!("\x1b[{}m", "1".repeat(bytes - 3));
    assert_eq!(run(Profile::Attach, &long(128)), long(128));
    assert_eq!(run(Profile::Attach, &format!("a{}b", long(129))), "ab");
}

#[test]
fn pos_an_emoji_with_a_joiner_and_a_selector_stays_whole() {
    let text = "\u{1f469}\u{200d}\u{1f4bb} \u{2764}\u{fe0f}";
    assert_eq!(run(Profile::App, text), text);
}

#[test]
fn pos_underline_colour_goes_and_the_rest_of_the_sgr_stays() {
    assert_eq!(run(Profile::Attach, "\x1b[1;58;2;3;4;7;31m"), "\x1b[1;31m");
    assert_eq!(run(Profile::Attach, "\x1b[4:3;38:5:9m"), "\x1b[4:3;38:5:9m");
}

#[test]
fn neg_an_sgr_emptied_by_the_removal_is_no_reset() {
    for seq in [
        "\x1b[58m",
        "\x1b[058;5;1m",
        "\x1b[58;9;1m",
        "\x1b[58;5m",
        "\x1b[38;9;58;5;1m",
    ] {
        assert_eq!(run(Profile::Attach, &format!("a{seq}b")), "ab", "{seq:?}");
    }
    assert_eq!(run(Profile::Attach, "\x1b[58;5;1;m"), "\x1b[0m");
    assert_eq!(run(Profile::Attach, "\x1b[1;58;9;31m"), "\x1b[1m");
    assert_eq!(
        run(Profile::Attach, "\x1b[038;5;58;58:5:1;4m"),
        "\x1b[038;5;58;4m"
    );
}

#[test]
fn pos_a_colour_value_of_58_stays() {
    for seq in ["\x1b[38;5;58m", "\x1b[48;2;58;5;1m", "\x1b[38:5:58m"] {
        assert_eq!(run(Profile::Attach, seq), seq, "{seq:?}");
    }
}

#[test]
fn neg_a_mode_number_over_u16_does_not_wrap_into_a_kept_mode() {
    // 65561 is 25 once it wraps at 65536.
    assert_eq!(run(Profile::Attach, "a\x1b[?65561hb"), "ab");
}

#[test]
fn neg_a_colour_selector_with_a_colon_takes_no_arguments() {
    assert_eq!(run(Profile::Attach, "a\x1b[38;5:3;58;5;1mb"), "ab");
}

#[test]
fn pos_a_mode_list_keeps_the_allowed_ones() {
    let [mixed, mouse, unknown, empty] = MODE_LISTS;
    assert_eq!(run(Profile::App, mixed), "\x1b[?25;2004h");
    assert_eq!(run(Profile::App, mouse), "");
    assert_eq!(run(Profile::Attach, unknown), "\x1b[?25l");
    assert_eq!(run(Profile::Attach, empty), "");
}

#[test]
fn neg_a_repeat_count_over_400_becomes_400() {
    for profile in PROFILES {
        for count in ["65535", "401", "99999999", "000401", "401;7"] {
            let out = run(profile, &format!("a\x1b[{count}bz"));
            assert_eq!(out, "a\x1b[400bz", "{count:?}");
            assert_eq!(run(profile, &out), out, "{count:?}");
        }
    }
}

#[test]
fn pos_a_repeat_count_of_400_or_less_stays() {
    for count in ["", "0", "12", "400", "0400", "400;99999", ";65535"] {
        let seq = format!("\x1b[{count}b");
        for profile in PROFILES {
            assert_eq!(run(profile, &seq), seq, "{seq:?}");
        }
    }
}

#[test]
fn pos_the_app_filter_over_the_attach_output_keeps_the_capped_count() {
    let raw = "a\x1b[?1003h\x1b[65535b";
    let attach = run(Profile::Attach, raw);
    assert_eq!(run(Profile::App, &attach), "a\x1b[400b");
    assert_eq!(run(Profile::App, raw), "a\x1b[400b");
}

#[test]
fn neg_a_repeat_count_cut_over_two_feeds_is_capped() {
    let mut filter = Filter::new(Profile::Attach);
    assert_eq!(filter.feed(b"a\x1b[655"), b"a");
    assert_eq!(filter.feed(b"35b"), b"\x1b[400b");
}

#[test]
fn neg_each_edge_of_the_invisible_characters_is_dropped() {
    for c in ['\u{2060}', '\u{feff}', '\u{e0000}', '\u{e007f}'] {
        assert_eq!(run(Profile::Attach, &format!("a{c}b")), "ab", "{c:?}");
    }
    // A flag of tag characters shows as the plain black flag.
    assert_eq!(
        run(Profile::App, "\u{1f3f4}\u{e0067}\u{e0062}\u{e007f}"),
        "\u{1f3f4}"
    );
}

#[test]
fn pos_the_neighbours_of_the_invisible_characters_stay() {
    for c in [
        '\u{ad}',
        '\u{2028}',
        '\u{200d}',
        '\u{fe0f}',
        '\u{205f}',
        '\u{2061}',
        '\u{fefe}',
        '\u{ff00}',
        '\u{dffff}',
        '\u{e0080}',
        '\u{e0100}',
    ] {
        let text = format!("a{c}b");
        assert_eq!(run(Profile::Attach, &text), text, "{c:?}");
    }
}

#[test]
fn neg_an_unended_string_holds_no_memory_and_ends_at_the_next_escape() {
    for start in ["\x1b]52;c;", "\x1bP", "\x1b[", "\x1b("] {
        let mut filter = Filter::new(Profile::Attach);
        // A CSI would end at an `A`, and an ESC with an intermediate too.
        let fill = match start {
            "\x1b[" => "1",
            "\x1b(" => " ",
            _ => "A",
        };
        let long = format!("{start}{}", fill.repeat(1 << 20));
        assert_eq!(filter.feed(long.as_bytes()), b"", "{start:?}");
        assert!(filter.held.len() <= 128, "{start:?}");
        assert_eq!(filter.feed(b"\x1b[mok"), b"\x1b[mok", "{start:?}");
    }
}

#[test]
fn neg_debug_of_a_filter_prints_no_held_byte() {
    let mut filter = Filter::new(Profile::Attach);
    filter.feed(b"\x1b[38;5;12");
    assert_eq!(
        format!("{filter:?}"),
        "Filter { profile: Attach, state: Csi, .. }"
    );
}

#[test]
fn neg_a_c1_control_in_utf8_starts_nothing() {
    assert_eq!(run(Profile::Attach, "\u{9b}31mx"), "31mx");
}

#[test]
fn neg_invalid_utf8_is_dropped() {
    for bytes in [
        &b"a\xff\xfeb"[..],
        b"a\x80b",
        b"a\xc0\xafb",
        b"a\xe0\x80\xafb",
        b"a\xed\xa0\x80b",
        b"a\xf4\x90\x80\x80b",
        b"a\xe2\x82b",
    ] {
        assert_eq!(run_bytes(Profile::Attach, bytes), "ab", "{bytes:?}");
    }
    assert_eq!(
        run_bytes(Profile::Attach, b"\xe2\x1b[1m\xf0\x9f\n\xc3A"),
        "\x1b[1m\nA"
    );
}

#[test]
fn pos_frames_and_focus_reports_are_tracked() {
    for profile in PROFILES {
        let mut filter = Filter::new(profile);
        assert!(!filter.in_frame() && !filter.focus_reports());
        filter.feed(b"\x1b[?2026h");
        assert!(filter.in_frame());
        filter.feed(b"\x1b[?2026l");
        assert!(!filter.in_frame());
        let out = filter.feed(b"\x1b[?25;1004h");
        assert!(filter.focus_reports());
        let want: &[u8] = if profile == Profile::App {
            b"\x1b[?25h"
        } else {
            b"\x1b[?25;1004h"
        };
        assert_eq!(out, want);
        filter.feed(b"\x1b[?1004l");
        assert!(!filter.focus_reports());
        filter.feed(b"\x1b[2026h\x1b[?2026$p\x1b]0;\x1b\\");
        assert!(!filter.in_frame());
    }
}
