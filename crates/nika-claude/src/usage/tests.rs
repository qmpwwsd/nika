//! What a scan counts: which lines give numbers, and when lines are one message. How the file
//! is read is in `reading`.

use std::path::Path;

use nika_platform::user::{Owner, current_owner};
use serde_json::{Value, json};

use super::{Resume, Scan, Tokens, UsageEntry, scan};
use crate::testing::ClaudeFixture;

mod reading;

/// 2026-01-01T10:59:59Z as an hour since 1970.
const HOUR: u64 = 490_906;
const SONNET: &str = "claude-sonnet-5-6";
const HAIKU: &str = "claude-haiku-5-5";

fn owner() -> Owner {
    current_owner().unwrap()
}

/// An assistant line without a message id.
fn assistant(model: &str, [input, output, read, write]: [u64; 4]) -> Value {
    json!({"type": "assistant", "timestamp": "2026-01-01T10:59:59Z", "message": {
        "model": model,
        "content": [{"type": "text", "text": "secret-word"}],
        "usage": {"input_tokens": input, "output_tokens": output,
            "cache_read_input_tokens": read, "cache_creation_input_tokens": write}}})
}

/// An assistant line of the message `id`.
fn of(id: &str, input: u64) -> Value {
    let mut line = assistant(SONNET, [input, 2, 3, 4]);
    line["message"]["id"] = json!(id);
    line
}

fn user() -> Value {
    json!({"type": "user", "timestamp": "2026-01-01T10:59:59Z",
        "message": {"content": "secret-word"}})
}

fn text(lines: &[Value]) -> Vec<u8> {
    lines
        .iter()
        .flat_map(|line| format!("{line}\n").into_bytes())
        .collect()
}

/// What a scan of `path` from `from` gives.
fn read_from(path: &Path, from: &Resume, budget: u64) -> (Vec<UsageEntry>, Scan) {
    let mut found = Vec::new();
    let scan = scan(path, &owner(), from, budget, &mut |entry| {
        found.push(entry.clone());
    })
    .unwrap();
    (found, scan)
}

/// The entries of a transcript of `bytes`, read in one go.
fn entries_of(bytes: &[u8]) -> Vec<UsageEntry> {
    let fixture = ClaudeFixture::new();
    let path = fixture.raw("t.jsonl", bytes);
    read_from(&path, &Resume::default(), u64::MAX).0
}

/// The input counts of `entries`.
fn numbers(entries: &[UsageEntry]) -> Vec<u64> {
    entries.iter().map(|entry| entry.tokens.input).collect()
}

/// The input counts of the entries of `lines`.
fn inputs(lines: &[Value]) -> Vec<u64> {
    numbers(&entries_of(&text(lines)))
}

fn tokens(input: u64, output: u64, cache_read: u64, cache_write: u64) -> Tokens {
    Tokens {
        input,
        output,
        cache_read,
        cache_write,
    }
}

#[test]
fn pos_each_assistant_entry_gives_its_numbers() {
    let mut later = assistant(HAIKU, [5, 0, 0, 0]);
    later["timestamp"] = json!("2026-01-01T11:00:00.000Z");
    later["message"]["usage"] = json!({"input_tokens": 5, "output_tokens": null});
    let found = entries_of(&text(&[assistant(SONNET, [1, 2, 3, 4]), user(), later]));
    let got: Vec<_> = found
        .iter()
        .map(|entry| (entry.hour, entry.model.as_str(), entry.tokens))
        .collect();
    assert_eq!(
        got,
        [
            (HOUR, SONNET, tokens(1, 2, 3, 4)),
            (HOUR + 1, HAIKU, tokens(5, 0, 0, 0)),
        ]
    );
}

#[test]
fn pos_the_largest_number_and_a_lone_surrogate_count() {
    let max = assistant(SONNET, [1_000_000_000_000, 0, 0, 0]);
    let cut = text(&[assistant(SONNET, [7, 0, 0, 0])]);
    let cut = String::from_utf8(cut)
        .unwrap()
        .replace("secret-word", r"cut \ud83d here");
    assert!(cut.contains(r"\ud83d"));
    let mut bytes = text(&[max]);
    bytes.extend_from_slice(cut.as_bytes());
    assert_eq!(numbers(&entries_of(&bytes)), [1_000_000_000_000, 7]);
}

#[test]
fn neg_other_lines_and_bad_numbers_give_nothing() {
    let good = || assistant(SONNET, [1, 2, 3, 4]);
    let with = |pointer: &str, value: Value| {
        let mut line = good();
        *line.pointer_mut(pointer).unwrap() = value;
        line
    };
    let without = |key: &str| {
        let mut line = good();
        line.as_object_mut().unwrap().remove(key);
        line
    };
    let mut bare = good();
    bare["message"].as_object_mut().unwrap().remove("usage");
    let mut system = good();
    system["type"] = json!("system");
    let mut summary = good();
    summary["type"] = json!("summary");
    let mut typed_user = good();
    typed_user["type"] = json!("user");
    let array = json!(["assistant", "2026-01-01T10:59:59Z", good()["message"]]);
    let lines = [
        user(),
        typed_user,
        system,
        summary,
        array,
        bare,
        without("timestamp"),
        without("message"),
        with("/timestamp", json!("yesterday")),
        with("/message/model", json!("")),
        with("/message/model", json!("<synthetic>")),
        with("/message/usage", json!({})),
        with("/message/usage", json!([1, 2, 3, 4])),
        with("/message", json!([null, SONNET, {"input_tokens": 1}])),
        with("/message/usage/input_tokens", json!(-1)),
        with("/message/usage/output_tokens", json!(1.5)),
        with("/message/usage/cache_read_input_tokens", json!("7")),
        with(
            "/message/usage/cache_creation_input_tokens",
            json!(1_000_000_000_001_u64),
        ),
        assistant(SONNET, [0, 0, 0, 0]),
    ];
    for line in &lines {
        assert_eq!(inputs(std::slice::from_ref(line)), [0; 0], "{line}");
    }
    assert_eq!(entries_of(b"{\n\n[]\nnull\n"), []);
}

#[test]
fn pos_a_repeated_entry_counts_once() {
    let a = || assistant(SONNET, [1, 2, 3, 4]);
    let b = || assistant(SONNET, [9, 2, 3, 4]);
    let mut a_later = a();
    a_later["timestamp"] = json!("2026-01-01T11:00:00Z");
    assert_eq!(inputs(&[a(), a(), a()]), [1]);
    assert_eq!(inputs(&[a(), a_later]), [1], "the hour is not compared");
    assert_eq!(inputs(&[a(), assistant(HAIKU, [1, 2, 3, 4])]), [1, 1]);
    assert_eq!(inputs(&[a(), b(), a()]), [1, 9, 1]);
    assert_eq!(inputs(&[a(), user(), a()]), [1]);
}

#[test]
fn pos_entries_of_one_message_count_once_with_its_last_numbers() {
    let mut last = of("msg_x", 7);
    last["timestamp"] = json!("2026-01-01T11:00:00Z");
    let found = entries_of(&text(&[of("msg_x", 1), of("msg_x", 5), user(), last]));
    let got: Vec<_> = found
        .iter()
        .map(|entry| (entry.hour, entry.tokens.input))
        .collect();
    assert_eq!(got, [(HOUR + 1, 7)]);
}

#[test]
fn pos_a_message_with_others_between_its_lines_counts_once() {
    let lines = [of("msg_x", 1), of("msg_y", 2), of("msg_x", 3)];
    assert_eq!(inputs(&lines), [2, 3]);
}

#[test]
fn pos_two_messages_with_equal_numbers_both_count() {
    assert_eq!(inputs(&[of("msg_x", 1), of("msg_y", 1)]), [1, 1]);
}

#[test]
fn neg_an_id_over_128_bytes_falls_back_to_the_numbers() {
    let long = |letter: &str| of(&letter.repeat(129), 1);
    assert_eq!(inputs(&[long("a"), long("b")]), [1]);
    let kept = |letter: &str| of(&letter.repeat(128), 1);
    assert_eq!(inputs(&[kept("a"), kept("b")]), [1, 1]);
}

#[test]
fn neg_an_id_that_is_no_text_leaves_the_numbers() {
    let ids = [json!(vec![0; 100_000]), json!({"a": ["b"]}), json!(7)];
    let others = [json!(-7), json!(1.5), json!(true), json!(null), json!("")];
    for id in ids.into_iter().chain(others) {
        let mut line = assistant(SONNET, [5, 2, 3, 4]);
        line["message"]["id"] = id;
        assert_eq!(inputs(&[line]), [5]);
    }
}

#[test]
fn neg_a_message_split_over_two_scans_around_another_counts_twice() {
    let fixture = ClaudeFixture::new();
    let path = fixture.raw("t.jsonl", &text(&[of("msg_x", 1), of("msg_y", 2)]));
    let (first, scan) = read_from(&path, &Resume::default(), u64::MAX);
    assert_eq!(numbers(&first), [1, 2]);
    let whole = text(&[of("msg_x", 1), of("msg_y", 2), of("msg_x", 1)]);
    let path = fixture.raw("t.jsonl", &whole);
    let (second, _) = read_from(&path, &scan.resume, u64::MAX);
    assert_eq!(numbers(&second), [1]);
}

/// The message `msg_0`, `others` other messages, then `msg_0` again with other numbers.
fn around(others: u64) -> Vec<u64> {
    let mut lines = vec![of("msg_0", 100)];
    lines.extend((1..=others).map(|at| of(&format!("msg_{at}"), at)));
    lines.push(of("msg_0", 200));
    inputs(&lines)
}

#[test]
fn pos_32_messages_are_held_at_once() {
    let found = around(31);
    assert_eq!(found.len(), 32);
    assert!(found.contains(&200) && !found.contains(&100));
}

#[test]
fn neg_a_line_after_32_other_messages_counts_again() {
    let found = around(32);
    assert_eq!(found.len(), 34);
    assert!(found.contains(&100) && found.contains(&200));
}

#[test]
fn pos_add_sums_each_number() {
    let mut sum = tokens(1, 2, 3, 4);
    sum.add(tokens(10, 20, 30, 40));
    assert_eq!(sum, tokens(11, 22, 33, 44));
}

#[test]
fn neg_add_stops_at_the_largest_number() {
    let mut sum = tokens(u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    sum.add(tokens(1, 1, 1, 1));
    assert_eq!(sum, tokens(u64::MAX, u64::MAX, u64::MAX, u64::MAX));
}

#[test]
fn neg_no_text_leaves_the_reader() {
    let fixture = ClaudeFixture::new();
    let lines = [user(), of("msg_hidden", 1), assistant(SONNET, [2, 2, 3, 4])];
    let path = fixture.raw("t.jsonl", &text(&lines));
    let (found, scan) = read_from(&path, &Resume::default(), u64::MAX);
    assert_eq!(found.len(), 2);
    let shown = format!("{found:?}{scan:?}");
    assert!(!shown.contains("secret-word"), "{shown}");
    assert!(!shown.contains("msg_hidden"), "{shown}");
}
