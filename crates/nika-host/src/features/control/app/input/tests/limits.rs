//! The limits of one request: 8 keys, one paste and 1024 characters of text in all.

use nika_kernel::error::ErrorCode;
use serde_json::{Value, json};

use super::{input, sent};
use crate::features::control::app::keys::tests::Agent;

const ONE_PASTE: &str = "must hold at most one paste";
const TEXT: &str = "must hold at most 1024 characters of text";

/// The request is invalid: nothing sent and no number of writes. Gives the error's `detail`.
fn invalid(agent: &Agent, data: &str) -> Value {
    let error = input(agent, data).expect_err("refused");
    assert_eq!(error.code, ErrorCode::Invalid, "{} bytes", data.len());
    assert_eq!(agent.rig.log(), Vec::<Vec<u8>>::new());
    error.detail.expect("a detail")
}

fn about_data(why: &str) -> Value {
    json!({"field": "data", "why": why})
}

#[test]
fn pos_eight_keys_and_a_text_of_1024_characters_are_taken() {
    let agent = Agent::idle();
    assert_eq!(input(&agent, &"\x1b[A".repeat(8)), sent(8, 0));

    // One text, in two chunks.
    assert_eq!(input(&agent, &"x".repeat(1024)), sent(2, 0));
}

#[test]
fn neg_nine_keys_in_one_request_are_invalid() {
    let agent = Agent::idle();

    invalid(&agent, &"\x1b[A".repeat(9));
    invalid(&agent, &format!("a{}", "\t".repeat(9)));
}

#[test]
fn neg_a_text_over_1024_characters_is_invalid() {
    let agent = Agent::idle();

    for data in [
        "x".repeat(1025),
        "\u{1f600}".repeat(1025),
        // A good piece before it does not go out.
        format!("\x1b[A{}", "x".repeat(1025)),
    ] {
        assert_eq!(invalid(&agent, &data), about_data(TEXT));
    }
}

/// The limit is over all the text of the request, whatever stands between.
#[test]
fn pos_1024_characters_split_by_a_key_are_taken() {
    let agent = Agent::idle();
    let data = format!("{}\t{}", "a".repeat(512), "b".repeat(512));

    assert_eq!(input(&agent, &data), sent(3, 0));

    assert_eq!(agent.rig.log().concat(), data.as_bytes());
}

#[test]
fn neg_1025_characters_split_by_a_key_or_a_paste_are_invalid() {
    let agent = Agent::idle();
    let (head, tail) = ("a".repeat(512), "b".repeat(513));

    for between in ["\t", "\x1b[200~c\x1b[201~"] {
        let data = format!("{head}{between}{tail}");
        assert_eq!(invalid(&agent, &data), about_data(TEXT), "{between:?}");
    }
}

#[test]
fn neg_two_pastes_in_one_request_are_invalid() {
    let agent = Agent::idle();

    let data = "a\x1b[200~b\x1b[201~\x1b[200~c\x1b[201~";

    assert_eq!(invalid(&agent, data), about_data(ONE_PASTE));
}

#[test]
fn pos_one_paste_with_text_before_and_after_goes_out_in_order() {
    let agent = Agent::idle();
    let data = "ab\x1b[200~c\x1b[201~de";

    assert_eq!(input(&agent, data), sent(3, 0));

    assert_eq!(agent.rig.log().concat(), data.as_bytes());
}

/// Invalid requests are refused before anything counts.
#[test]
fn neg_an_invalid_request_counts_nothing() {
    let agent = Agent::idle();
    let two_pastes = "\x1b[200~b\x1b[201~".repeat(2);
    let long = format!("{}\t{}", "a".repeat(1024), "b");
    for data in [&"\t".repeat(9), &two_pastes, &long] {
        for _ in 0..25 {
            invalid(&agent, data);
        }
    }

    assert_eq!(input(&agent, "a"), sent(1, 0));
}
