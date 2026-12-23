//! Lines as entries, and the picture types, over synthetic lines.

use nika_kernel::view::{EntryImage, EntryKind, HistoryEntry, ImageType, Speaker};
use serde_json::{Value, json};

use super::entries::{RawEntry, entries_of_line};
use crate::picture::{B64_MAX, IMAGE_MAX, base64_size, declared, sniff};

/// The offset of every line.
const AT: u64 = 100;
/// The time of every line, Unix milliseconds.
const T: u64 = 1_765_800_000_000;

/// A transcript line of `role` with `content`.
fn line(role: &str, content: &Value) -> Vec<u8> {
    json!({"type": role, "timestamp": "2025-12-15T12:00:00Z", "message": {"content": content}})
        .to_string()
        .into_bytes()
}

fn raw(role: &str, content: &Value) -> Vec<RawEntry> {
    entries_of_line(AT, &line(role, content))
}

fn entries(role: &str, content: &Value) -> Vec<HistoryEntry> {
    raw(role, content)
        .into_iter()
        .map(|raw| raw.entry)
        .collect()
}

/// The only entry of a line of `role` with `content`.
fn one(role: &str, content: &Value) -> HistoryEntry {
    let mut found = entries(role, content);
    assert_eq!(found.len(), 1, "{content}");
    found.remove(0)
}

fn text(words: &str) -> Value {
    json!({"type": "text", "text": words})
}

fn call(name: &Value, id: &Value) -> Value {
    json!({"type": "tool_use", "id": id, "name": name, "input": {"a": 1}})
}

fn result(content: &Value) -> Value {
    json!({"type": "tool_result", "tool_use_id": "toolu_1", "content": content})
}

fn picture(media_type: &str, data: &str) -> Value {
    json!({"type": "image",
        "source": {"type": "base64", "media_type": media_type, "data": data}})
}

fn refs(entry: &HistoryEntry) -> Vec<&str> {
    entry
        .images
        .iter()
        .map(|image| image.r#ref.as_str())
        .collect()
}

#[test]
fn pos_each_block_is_an_entry_in_order() {
    let said = one("user", &json!("hi"));
    assert_eq!(
        (said.id.as_str(), said.role, said.kind, said.text.as_str()),
        ("100:0", Speaker::User, EntryKind::Text, "hi")
    );
    assert_eq!(said.at, Some(T));

    let blocks = json!([
        {"type": "thinking", "thinking": "hm"},
        text("I read it."),
        {"type": "tool_use", "id": "toolu_1", "name": "Read", "input": {"a": 1}},
    ]);
    let got: Vec<_> = entries("assistant", &blocks)
        .into_iter()
        .map(|e| (e.id, e.role, e.kind, e.text, e.tool))
        .collect();
    let by = Speaker::Assistant;
    let want = [
        ("100:0", EntryKind::Thinking, "hm", None),
        ("100:1", EntryKind::Text, "I read it.", None),
        ("100:2", EntryKind::ToolUse, r#"{"a":1}"#, Some("Read")),
    ]
    .map(|(id, kind, words, tool)| {
        let tool = tool.map(str::to_owned);
        (id.to_owned(), by, kind, words.to_owned(), tool)
    });
    assert_eq!(got, want);

    let answered = one("user", &json!([result(&json!("ok"))]));
    assert_eq!(
        (answered.role, answered.kind, answered.text.as_str()),
        (Speaker::User, EntryKind::ToolResult, "ok")
    );
}

#[test]
fn pos_the_text_parts_of_a_tool_result_are_joined() {
    let parts = json!([text("a"), 7, {"type": "other", "text": "no"}, text("b")]);
    assert_eq!(one("user", &json!([result(&parts)])).text, "a\nb");
}

#[test]
fn pos_newlines_and_tabs_stay_and_controls_go() {
    let entry = one("user", &json!("a\n\tb\u{1b}[31m\u{202e}"));
    assert_eq!(entry.text, "a\n\tb");
    assert!(!entry.truncated);
}

#[test]
fn pos_an_entry_over_32_kib_is_cut_and_flagged() {
    let long = "é".repeat(20_000);
    let said = one("user", &json!(long));
    assert_eq!(said.text, "é".repeat(16_384));
    assert!(said.truncated);

    // One byte more in front, so the limit falls inside a character.
    let odd = one("user", &json!(format!("a{long}")));
    assert_eq!(odd.text.len(), 32_767);
    assert!(odd.truncated);

    let input = json!({"type": "tool_use", "name": "Write", "input": {"a": long}});
    let used = one("assistant", &json!([input]));
    assert!(used.text.len() <= 32_768 && used.text.len() > 32_700);
    assert!(used.truncated);

    let exact = one("user", &json!("a".repeat(32_768)));
    assert_eq!((exact.text.len(), exact.truncated), (32_768, false));
}

#[test]
fn pos_block_numbers_count_what_is_left_out() {
    assert_eq!(one("user", &json!([text(""), text("a")])).id, "100:1");
    assert_eq!(one("user", &json!([null, 7, text("a")])).id, "100:2");
}

#[test]
fn pos_an_empty_tool_result_stays_and_empty_text_goes() {
    let blocks = json!([
        text(""),
        text("\u{202e}"),
        {"type": "thinking", "thinking": ""},
        {"type": "tool_use", "name": "Read"},
        result(&json!("")),
    ]);
    let entry = one("user", &blocks);
    assert_eq!(
        (entry.id.as_str(), entry.kind, entry.text.as_str()),
        ("100:4", EntryKind::ToolResult, "")
    );
}

#[test]
fn pos_the_keys_of_a_tool_input_are_sorted() {
    let line = br#"{"type":"assistant","message":{"content":[
        {"type":"tool_use","name":"Read","input":{"b":1,"a":2}}]}}"#;
    let line: Vec<u8> = line.iter().copied().filter(|&byte| byte != b'\n').collect();
    let found = entries_of_line(AT, &line);
    assert_eq!(found[0].entry.text, r#"{"a":2,"b":1}"#);
}

#[test]
fn neg_other_lines_give_nothing() {
    for bytes in [
        br#"{"type":"summary","message":{"content":"x"}}"#.to_vec(),
        br"{".to_vec(),
        br"[]".to_vec(),
        br#"{"type":"user"}"#.to_vec(),
        br#"{"type":"user","message":"x"}"#.to_vec(),
        line("user", &json!(7)),
        line(
            "user",
            &json!([null, 7, "x", {"type": "unknown"}, {"type": "text", "text": 7}]),
        ),
    ] {
        let shown = String::from_utf8_lossy(&bytes).into_owned();
        assert!(entries_of_line(AT, &bytes).is_empty(), "{shown}");
    }
}

#[test]
fn neg_a_reply_without_message_gives_no_entry() {
    let bare = br#"{"type":"assistant","timestamp":"2025-12-15T12:00:00Z"}"#;
    assert!(entries_of_line(AT, bare).is_empty());
}

#[test]
fn pos_a_lone_surrogate_loses_no_entry() {
    let cut = br#"{"type":"user","message":{"content":"cut \ud83d"}}"#;
    let found = entries_of_line(AT, cut);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].entry.text, "cut \u{fffd}");
    assert_eq!(found[0].entry.at, None);
}

#[test]
fn neg_an_unusable_tool_name_is_none() {
    for name in [json!(7), json!(""), json!("\u{202e}"), Value::Null] {
        let entry = one("assistant", &json!([call(&name, &json!("toolu_1"))]));
        assert_eq!(entry.tool, None, "{name}");
    }
    let long = one(
        "assistant",
        &json!([call(&json!("x".repeat(300)), &json!("t"))]),
    );
    assert_eq!(long.tool, Some("x".repeat(200)));
}

#[test]
fn pos_a_picture_is_an_entry_with_its_type_and_size() {
    for (data, size) in [("AAAA", 3), ("AAA=", 2), ("AA==", 1)] {
        let entry = one("user", &json!([picture("image/png", data)]));
        assert_eq!((entry.kind, entry.text.as_str()), (EntryKind::Image, ""));
        assert_eq!(
            (entry.media, entry.size),
            (Some(ImageType::Png), Some(size))
        );
    }
    let url = json!({"type": "image", "source": {"type": "url", "url": "x"}});
    for block in [
        picture("image/svg+xml", "AAAA"),
        picture("image/PNG", "AAAA"),
        url,
        json!({"type": "image"}),
        json!({"type": "image", "source": 7}),
    ] {
        let entry = one("user", &json!([block]));
        assert_eq!((entry.media, entry.size), (None, None), "{block}");
    }
    let odd = one("user", &json!([picture("image/jpeg", "AAA")]));
    assert_eq!((odd.media, odd.size), (Some(ImageType::Jpeg), None));
}

#[test]
fn pos_pictures_in_a_tool_result_carry_refs() {
    let part = picture("image/png", "AAAA");
    let pair = one("user", &json!([result(&json!([text("see"), part]))]));
    let want = EntryImage {
        r#ref: nika_kernel::ids::ImageRef::parse("100:0.1").unwrap(),
        media: Some(ImageType::Png),
        size: Some(3),
    };
    assert_eq!((pair.images, pair.images_more), (vec![want], 0));
    assert_eq!(pair.text, "see");

    let ten = one(
        "user",
        &json!([result(&Value::Array(vec![part.clone(); 10]))]),
    );
    assert_eq!((ten.images.len(), ten.images_more), (8, 2));
    assert_eq!(refs(&ten).last(), Some(&"100:0.7"));

    let mut many = vec![text("t"); 999];
    many.extend([part.clone(), part.clone()]);
    let capped = one("user", &json!([result(&Value::Array(many))]));
    assert_eq!(refs(&capped), ["100:0.999"]);
    assert_eq!(capped.images_more, 0);

    let nested = one("user", &json!([result(&json!([result(&json!([part]))]))]));
    assert_eq!(nested.images, Vec::new());
}

#[test]
fn neg_only_a_tool_result_carries_images() {
    let part = picture("image/png", "AAAA");
    let blocks = json!([
        {"type": "text", "text": "a", "content": [part]},
        {"type": "tool_use", "name": "Read", "input": {"content": [part]}, "content": [part]},
        part,
        result(&json!("string")),
        result(&json!({"type": "image"})),
    ]);
    let found = entries("user", &blocks);
    assert_eq!(found.len(), 5);
    for entry in found {
        assert!(
            entry.images.is_empty() && entry.images_more == 0,
            "{}",
            entry.id
        );
    }
}

#[test]
fn pos_only_agent_and_task_calls_keep_their_id() {
    for (name, id, kept) in [
        ("Agent", json!("toolu_1"), true),
        ("Task", json!("toolu_1"), true),
        ("Read", json!("toolu_1"), false),
        ("agent", json!("toolu_1"), false),
        ("Agent", json!("not an id"), false),
        ("Agent", json!(7), false),
    ] {
        let found = raw("assistant", &json!([call(&json!(name), &id)]));
        assert_eq!(found[0].tool_use.is_some(), kept, "{name} {id}");
    }
}

#[test]
fn neg_the_tool_use_id_reaches_no_entry_and_no_debug_text() {
    let found = raw(
        "assistant",
        &json!([call(&json!("Agent"), &json!("toolu_secret"))]),
    );
    assert!(found[0].tool_use.is_some());
    let shown = format!("{found:?}");
    let wire = serde_json::to_string(&found[0].entry).unwrap();
    assert!(!shown.contains("toolu_secret"), "{shown}");
    assert!(!wire.contains("toolu_secret"), "{wire}");
}

#[test]
fn pos_the_wire_shape_leaves_out_what_is_empty() {
    let entry = one("user", &json!("hi"));
    assert_eq!(
        serde_json::to_value(&entry).unwrap(),
        json!({"id": "100:0", "at": T, "role": "user", "kind": "text", "text": "hi",
            "tool": null, "media": null, "size": null, "truncated": false, "subagent": null})
    );

    let parts = vec![picture("image/webp", "AAAA"); 9];
    let full = one("user", &json!([result(&Value::Array(parts))]));
    let wire = serde_json::to_value(&full).unwrap();
    assert_eq!(wire["images_more"], 1);
    assert_eq!(
        wire["images"][0],
        json!({"ref": "100:0.0", "media": "webp", "size": 3})
    );
    assert_eq!(serde_json::from_value::<HistoryEntry>(wire).unwrap(), full);
}

#[test]
fn pos_types_by_magic_bytes() {
    let cases: [(&[u8], ImageType); 5] = [
        (b"\x89PNG\r\n\x1a\n", ImageType::Png),
        (b"\xff\xd8\xff", ImageType::Jpeg),
        (b"GIF87a", ImageType::Gif),
        (b"GIF89a", ImageType::Gif),
        (b"RIFF\x00\x00\x00\x00WEBP", ImageType::Webp),
    ];
    for (bytes, kind) in cases {
        assert_eq!(sniff(bytes), Some(kind), "{bytes:?}");
        let mut off = bytes.to_vec();
        off[0] ^= 1;
        assert_eq!(sniff(&off), None, "{off:?}");
        assert_eq!(sniff(&bytes[..bytes.len() - 1]), None, "{bytes:?}");
    }
    let others: [&[u8]; 5] = [
        b"%PDF-1.7",
        b"<svg xmlns=\"x\"/>",
        b"GIF88a",
        b"RIFF\x00\x00\x00\x00WAVE",
        b"",
    ];
    for bytes in others {
        assert_eq!(sniff(bytes), None, "{bytes:?}");
    }
}

#[test]
fn pos_the_four_declared_types_and_the_size_limits() {
    for (media_type, kind) in [
        ("image/png", ImageType::Png),
        ("image/jpeg", ImageType::Jpeg),
        ("image/gif", ImageType::Gif),
        ("image/webp", ImageType::Webp),
    ] {
        assert_eq!(declared(media_type), Some(kind));
    }
    assert_eq!(base64_size(""), Some(0));
    assert_eq!(IMAGE_MAX, 8_388_608);
    assert_eq!(B64_MAX, 11_184_812);
}

#[test]
fn neg_another_media_type_is_not_declared() {
    for media_type in ["image/svg+xml", "image/PNG", "png", "image/png ", ""] {
        assert_eq!(declared(media_type), None, "{media_type}");
    }
    assert_eq!(base64_size("A"), None);
}
