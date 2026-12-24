//! The readers count cells with `cell_width`; the screen they read counts them with `vt100`.

use super::read;
use crate::text::{cell_width, width};

/// The cells `Term` gives `text`: how far it moves the cursor past an `a` in front of it.
fn shown_width(text: &str) -> usize {
    let cursor = read(40, 10, format!("a{text}").as_bytes()).screen().cursor;
    usize::from(cursor.col) - 1
}

#[test]
fn pos_cell_width_is_what_the_terminal_shows() {
    let classes = "\u{231a}\u{2705}\u{1f680}\u{ad}\u{483}\u{2e9a}\u{3040}\u{20f1}\u{302a}\u{3164}";
    // The glyphs Claude draws its own screen with.
    let glyphs = "\u{276f}\u{23fa}\u{23bf}\u{273b}\u{2733}\u{2722}\u{2736}\u{273d}\u{b7}\
                  \u{2500}\u{2594}\u{2502}\u{256d}\u{254c}\u{2610}\u{2612}\u{2714}\u{2702}\
                  \u{2190}\u{2191}\u{2192}\u{2193}\u{23f5}\u{23f8}\u{25fc}\u{25fb}\u{2026}";
    let differ: Vec<String> = classes
        .chars()
        .chain(glyphs.chars())
        .filter_map(|c| {
            let (ours, shown) = (cell_width(c), shown_width(&c.to_string()));
            (ours != shown).then(|| format!("{:x}: {ours} and {shown}", u32::from(c)))
        })
        .collect();
    assert!(differ.is_empty(), "{differ:?}");
}

#[test]
fn neg_a_control_is_never_put_in_a_cell_and_counts_as_one() {
    for c in ['\u{0}', '\u{7f}', '\u{85}'] {
        assert_eq!(shown_width(&c.to_string()), 0, "{:x}", u32::from(c));
        assert_eq!(cell_width(c), 1, "{:x}", u32::from(c));
    }
}

/// U+FE0F after a character widens the terminal's cell where the pair is two cells wide.
#[test]
fn pos_a_variation_selector_widens_the_width_as_the_terminals_cell() {
    let texts = [
        "\u{1f5a5}\u{fe0f}",
        "\u{1f5d1}\u{fe0f}",
        "\u{1f3f7}\u{fe0f}",
        "\u{26a0}\u{fe0f}",
        "1\u{fe0f}",
        "\u{fe0f}",
        "\u{fe0f}x",
        "\u{2705}\u{fe0f}",
        "\u{26a0}\u{fe0f}\u{fe0f}",
        "e\u{301}\u{fe0f}",
        "\u{26a0}\u{301}\u{fe0f}",
        // Another zero-width mark between the character and the selector.
        "\u{2018}\u{fe01}\u{fe0f}",
        // A cell takes a mark while it holds under 18 bytes: the selector is kept after 5
        // accents and dropped after 6.
        "\u{2018}\u{fe01}\u{301}\u{301}\u{301}\u{301}\u{301}\u{fe0f}",
        "\u{2018}\u{fe01}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{fe0f}",
    ];
    let differ: Vec<String> = texts
        .iter()
        .filter_map(|text| {
            let (ours, shown) = (width(text), shown_width(text));
            (ours != shown).then(|| format!("{text:?}: {ours} and {shown}"))
        })
        .collect();
    assert!(differ.is_empty(), "{differ:?}");
    assert_eq!(width("\u{26a0}\u{fe0f}"), 2);
    assert_eq!(width("\u{2018}\u{fe01}\u{fe0f}"), 2);
}

#[test]
fn pos_a_joined_pair_is_as_wide_as_its_parts() {
    let coder = "\u{1f469}\u{200d}\u{1f4bb}";
    assert_eq!((width(coder), shown_width(coder)), (4, 4));
}
