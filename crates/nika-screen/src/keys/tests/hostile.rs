//! Every short input over a small alphabet: nothing panics and no piece is unsafe.

use crate::keys::{InputPiece, LiveInput, NamedKey, classify};

/// Feeds `classify` every input of up to four tokens and checks what comes out.
fn every_input_of(tokens: [&str; 9]) {
    let mut inputs = vec![String::new()];
    let mut from = 0;
    for _ in 0..4 {
        let to = inputs.len();
        for i in from..to {
            for token in tokens {
                inputs.push(format!("{}{token}", inputs[i]));
            }
        }
        from = to;
    }
    assert_eq!(inputs.len(), 7381);
    for data in &inputs {
        let LiveInput::Pieces { pieces, .. } = classify(data) else {
            continue;
        };
        let alone = pieces.len() == 1;
        for piece in pieces {
            match piece {
                InputPiece::Text(text) => {
                    assert!(!text.chars().any(char::is_control), "{data:?}");
                }
                InputPiece::Paste(text) => {
                    let bad = |c| c == '\x1b' || ('\u{80}'..='\u{9f}').contains(&c);
                    assert!(!text.chars().any(bad), "{data:?}");
                }
                InputPiece::Key(key) => assert!(key != NamedKey::Enter || alone, "{data:?}"),
            }
        }
    }
}

#[test]
fn neg_no_short_input_panics_or_puts_a_control_in_a_text() {
    every_input_of(["\x1b", "[", "O", "A", "~", "2", "0", "\r", "a"]);
}

#[test]
fn neg_no_short_input_of_marks_and_wide_characters_is_unsafe() {
    every_input_of([
        "\x1b[200~",
        "\x1b[201~",
        "é",
        "\u{9b}",
        "\n",
        "\r",
        "\x1b",
        "1",
        "\x7f",
    ]);
}
