//! Lines as entries and the picture types over synthetic lines, then pages over files made here.
//! Over 400 lines: all cases of one module, which share their fixtures.

use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime};

use nika_kernel::base64::encode;
use nika_kernel::frame::MAX_FRAME_BYTES;
use nika_kernel::ids::{ImageRef, SubagentId};
use nika_kernel::proto::Answer;
use nika_kernel::view::{
    EntryImage, EntryKind, HistoryEntry, HistoryPage, ImageType, LIMIT_DEFAULT, LIMIT_MAX,
    PAGE_MAX, PageRequest, Speaker,
};
use nika_platform::testing::TempDir;
use nika_platform::user::{Owner, current_owner};
use serde_json::{Value, json};

use super::entries::{RawEntry, entries_of_line};
use super::long::whole_line;
use super::{HistoryError, HistoryReader, Picture, PictureError, RawPage};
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

/// The entries built from the bytes of one line at [`AT`].
fn built(bytes: &[u8]) -> Vec<RawEntry> {
    entries_of_line(AT, bytes, PAGE_MAX).entries
}

fn raw(role: &str, content: &Value) -> Vec<RawEntry> {
    built(&line(role, content))
}

fn entries(role: &str, content: &Value) -> Vec<HistoryEntry> {
    raw(role, content)
        .into_iter()
        .map(|raw| raw.entry().clone())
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
    let found = built(&line);
    assert_eq!(found[0].entry().text, r#"{"a":2,"b":1}"#);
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
        assert!(built(&bytes).is_empty(), "{shown}");
    }
}

#[test]
fn neg_a_reply_without_message_gives_no_entry() {
    let bare = br#"{"type":"assistant","timestamp":"2025-12-15T12:00:00Z"}"#;
    assert!(built(bare).is_empty());
}

#[test]
fn pos_a_lone_surrogate_loses_no_entry() {
    let cut = br#"{"type":"user","message":{"content":"cut \ud83d"}}"#;
    let found = built(cut);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].entry().text, "cut \u{fffd}");
    assert_eq!(found[0].entry().at, None);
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
        assert_eq!(found[0].tool_use().is_some(), kept, "{name} {id}");
    }
}

#[test]
fn neg_the_tool_use_id_reaches_no_entry_and_no_debug_text() {
    let found = raw(
        "assistant",
        &json!([call(&json!("Agent"), &json!("toolu_secret"))]),
    );
    assert!(found[0].tool_use().is_some());
    let shown = format!("{found:?}");
    let wire = serde_json::to_string(found[0].entry()).unwrap();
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

// Pages.

const MIB: usize = 1_048_576;
const LINE_MAX: usize = 16 * MIB;

fn me() -> Owner {
    current_owner().unwrap()
}

/// A transcript file of its own.
struct Fx {
    _dir: TempDir,
    path: PathBuf,
}

impl Fx {
    fn new(bytes: &[u8]) -> Self {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("t.jsonl");
        fs::write(&path, bytes).unwrap();
        Self { _dir: dir, path }
    }

    fn of(lines: &[Vec<u8>]) -> Self {
        Self::new(&join(lines))
    }

    fn append(&self, bytes: &[u8]) {
        let mut file = File::options().append(true).open(&self.path).unwrap();
        file.write_all(bytes).unwrap();
    }

    fn size(&self) -> u64 {
        fs::metadata(&self.path).unwrap().len()
    }
}

/// `lines`, each with its newline.
fn join(lines: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for one in lines {
        out.extend_from_slice(one);
        out.push(b'\n');
    }
    out
}

/// The offset of each of `lines` in [`join`] of them.
fn offsets(lines: &[Vec<u8>]) -> Vec<u64> {
    let mut at = 0;
    lines
        .iter()
        .map(|one| {
            let start = at;
            at += u64::try_from(one.len()).unwrap() + 1;
            start
        })
        .collect()
}

fn say(number: usize) -> Vec<u8> {
    line("user", &json!(format!("m{number:04}")))
}

fn many(count: usize) -> Vec<Vec<u8>> {
    (0..count).map(say).collect()
}

/// A line of `len` bytes, newline included, whose one entry is a tool result of `z`.
fn bulky(len: usize) -> Vec<u8> {
    let bare = line("user", &json!([result(&json!(""))])).len();
    let text = "z".repeat(len - 1 - bare);
    line("user", &json!([result(&json!(text))]))
}

/// A line of one text block per item.
fn crowd(texts: impl IntoIterator<Item = String>) -> Vec<u8> {
    let blocks: Vec<Value> = texts.into_iter().map(|words| text(&words)).collect();
    line("assistant", &Value::Array(blocks))
}

/// `count` text blocks of `b<n>`; block 0 is 1.2 MB when `big`, so the line is long.
fn numbered(count: usize, big: bool) -> Vec<u8> {
    crowd((0..count).map(|n| {
        if big && n == 0 {
            "z".repeat(1_200_000)
        } else {
            format!("b{n}")
        }
    }))
}

/// Text blocks of 32 KiB each.
fn full_blocks(count: usize) -> Vec<u8> {
    crowd((0..count).map(|_| "y".repeat(32_768)))
}

fn request(before: Option<u64>, limit: u16) -> PageRequest {
    PageRequest { before, limit }
}

fn ask(reader: &HistoryReader, fx: &Fx, before: Option<u64>, limit: u16) -> RawPage {
    reader
        .page(&fx.path, &me(), &request(before, limit))
        .unwrap()
}

fn ids(page: &RawPage) -> Vec<String> {
    page.entries.iter().map(|e| e.entry().id.clone()).collect()
}

fn texts(page: &RawPage) -> Vec<&str> {
    page.entries
        .iter()
        .map(|e| e.entry().text.as_str())
        .collect()
}

/// The ids of every page from the newest back, oldest first, and how many pages there were.
fn walk(reader: &HistoryReader, fx: &Fx, limit: u16) -> (Vec<String>, usize) {
    let mut pages = Vec::new();
    let mut before = None;
    for count in 1..10_000 {
        let page = ask(reader, fx, before, limit);
        pages.push(ids(&page));
        let Some(next) = page.next_before else {
            pages.reverse();
            return (pages.concat(), count);
        };
        assert!(before.is_none_or(|last| next < last), "no step back");
        before = Some(next);
    }
    panic!("the walk does not end");
}

/// The id of block `block` of the line at `offset`.
fn id(offset: u64, block: usize) -> String {
    format!("{offset}:{block}")
}

/// The first block of each line.
fn firsts(lines: &[Vec<u8>]) -> Vec<String> {
    offsets(lines).iter().map(|&at| id(at, 0)).collect()
}

/// The entries of `page` as they are on the wire, every call linked to a subagent.
fn linked(page: &RawPage) -> Vec<HistoryEntry> {
    page.entries
        .iter()
        .map(|raw| {
            let mut entry = raw.entry().clone();
            if raw.tool_use().is_some() {
                entry.subagent = Some(SubagentId::parse(&"a".repeat(64)).unwrap());
            }
            entry
        })
        .collect()
}

fn entry_bytes(entries: &[HistoryEntry]) -> usize {
    entries
        .iter()
        .map(|entry| serde_json::to_vec(entry).unwrap().len() + 1)
        .sum()
}

#[test]
fn pos_the_limits_are_pinned() {
    assert_eq!((LIMIT_DEFAULT, LIMIT_MAX, PAGE_MAX), (50, 200, 900_000));
}

#[test]
fn pos_the_default_page_is_the_last_50() {
    let lines = many(120);
    let page = ask(&HistoryReader::new(), &Fx::of(&lines), None, LIMIT_DEFAULT);
    assert_eq!(ids(&page), firsts(&lines)[70..]);
    assert_eq!(page.next_before, Some(offsets(&lines)[70]));
    assert!(!page.cut);
}

#[test]
fn pos_walking_back_meets_every_entry_once() {
    let reader = HistoryReader::new();
    let short = many(120);
    let fx = Fx::of(&short);
    for limit in [1, 7, 50, 200] {
        assert_eq!(walk(&reader, &fx, limit).0, firsts(&short), "{limit}");
    }
    assert_eq!(walk(&reader, &fx, 50).1, 3);

    // Windows that start inside a line and inside a character.
    let wide: Vec<_> = (0..1500)
        .map(|n| line("user", &json!(format!("{n:05} {}", "日本語".repeat(300)))))
        .collect();
    let fx = Fx::of(&wide);
    assert!(fx.size() > 3 * 1024 * 1024);
    for limit in [1, 7, 50, 200] {
        assert_eq!(walk(&reader, &fx, limit).0, firsts(&wide), "{limit}");
    }
}

#[test]
fn pos_a_message_stays_whole_at_the_limit() {
    let three = line(
        "assistant",
        &json!([text("a"), text("b"), call(&json!("X"), &json!("t"))]),
    );
    let lines = [say(1), three, say(2)];
    let reader = HistoryReader::new();
    let fx = Fx::of(&lines);
    let page = ask(&reader, &fx, Some(offsets(&lines)[2]), 1);
    assert_eq!(texts(&page), ["a", "b", r#"{"a":1}"#]);
    assert_eq!(page.next_before, Some(offsets(&lines)[1]));
    let (all, pages) = walk(&reader, &fx, 1);
    assert_eq!((all.len(), pages), (5, 3));
}

#[test]
fn pos_before_zero_and_an_empty_file_are_empty_pages() {
    let reader = HistoryReader::new();
    let other = [br#"{"type":"summary"}"#.to_vec()];
    for (fx, before) in [
        (Fx::of(&many(3)), Some(0)),
        (Fx::new(b""), None),
        (Fx::new(b""), Some(0)),
        (Fx::of(&other), None),
    ] {
        let page = ask(&reader, &fx, before, LIMIT_DEFAULT);
        assert!(page.entries.is_empty());
        assert_eq!((page.next_before, page.cut), (None, false));
    }
}

#[test]
fn neg_a_before_past_the_end_is_refused() {
    let reader = HistoryReader::new();
    let fx = Fx::of(&many(3));
    let past = reader.page(&fx.path, &me(), &request(Some(fx.size() + 1), 50));
    assert_eq!(past.unwrap_err(), HistoryError::BeforePastEnd);
    let at_end = ask(&reader, &fx, Some(fx.size()), 50);
    assert_eq!(ids(&at_end), ids(&ask(&reader, &fx, None, 50)));
}

#[test]
fn neg_a_before_inside_a_line_gives_only_earlier_lines() {
    let lines = many(5);
    let at = offsets(&lines);
    let reader = HistoryReader::new();
    let fx = Fx::of(&lines);
    // The second one is at the newline of the third line, so its JSON is whole.
    for before in [at[2] + 20, at[3] - 1] {
        let page = ask(&reader, &fx, Some(before), 50);
        assert_eq!(texts(&page), ["m0000", "m0001"], "{before}");
        assert_eq!(page.next_before, None);
    }
}

#[test]
fn neg_a_limit_out_of_range_is_held_in_it() {
    let reader = HistoryReader::new();
    let fx = Fx::of(&many(300));
    assert_eq!(ask(&reader, &fx, None, 0).entries.len(), 1);
    assert_eq!(ask(&reader, &fx, None, u16::MAX).entries.len(), 200);
}

#[test]
fn pos_ids_do_not_move_when_the_file_grows() {
    let reader = HistoryReader::new();
    let lines = [say(1), numbered(2, false), say(2)];
    let fx = Fx::of(&lines);
    let before = ids(&ask(&reader, &fx, None, 50));
    fx.append(&join(&[say(3)]));
    let after = ids(&ask(&reader, &fx, None, 50));
    assert_eq!(after[..before.len()], before);
    assert_eq!(after.len(), before.len() + 1);
}

#[test]
fn pos_a_line_over_the_window_is_read_whole() {
    let reader = HistoryReader::new();
    let long = bulky(3 * MIB / 2);
    for lines in [
        vec![say(1), long.clone(), say(2)],
        vec![say(1), long.clone()],
        vec![long.clone(), say(2)],
        vec![long.clone()],
    ] {
        let fx = Fx::of(&lines);
        assert_eq!(walk(&reader, &fx, 1).0, firsts(&lines));
        assert_eq!(walk(&reader, &fx, 50).0, firsts(&lines));
    }

    let lines = [say(1), long, say(2)];
    let at = offsets(&lines);
    let fx = Fx::of(&lines);
    let inside = ask(&reader, &fx, Some(at[1] + 1_300_000), 50);
    assert!(inside.entries.is_empty());
    assert_eq!(inside.next_before, Some(at[1]));

    let fits = [say(1), bulky(LINE_MAX), say(2)];
    assert_eq!(walk(&reader, &Fx::of(&fits), 50).0, firsts(&fits));
    let over = [say(1), bulky(LINE_MAX + 1), say(2)];
    let want = [firsts(&over)[0].clone(), firsts(&over)[2].clone()];
    assert_eq!(walk(&reader, &Fx::of(&over), 50).0, want);
}

#[test]
fn neg_a_line_without_a_start_in_32_mib_ends_the_walk_anyway() {
    let fx = Fx::of(&[say(1)]);
    let head = fx.size();
    let mut file = File::options().write(true).open(&fx.path).unwrap();
    file.set_len(head + 40 * 1024 * 1024).unwrap();
    file.seek(SeekFrom::End(0)).unwrap();
    file.write_all(&join(&[Vec::new(), say(2)])).unwrap();
    let late = fx.size() - u64::try_from(say(2).len()).unwrap() - 1;
    let (all, pages) = walk(&HistoryReader::new(), &fx, 50);
    assert_eq!(all, [id(0, 0), id(late, 0)]);
    assert!(pages <= 5, "{pages}");
}

#[test]
fn neg_a_long_line_still_being_written_is_not_cached() {
    let reader = HistoryReader::new();
    let fx = Fx::of(&[say(1)]);
    let long = bulky(3 * MIB / 2);
    fx.append(&long[..1_400_000]);
    let cut = ask(&reader, &fx, None, 50);
    assert!(cut.entries.is_empty());
    let behind = ask(&reader, &fx, cut.next_before, 50);
    assert_eq!(texts(&behind), ["m0001"]);

    // Whole JSON, still no newline: shown, and read again every time.
    fx.append(&long[1_400_000..]);
    let reads = reader.probe.long_reads.load(SeqCst);
    for _ in 0..2 {
        assert_eq!(ask(&reader, &fx, None, 50).entries.len(), 1);
    }
    assert_eq!(reader.probe.long_reads.load(SeqCst), reads + 2);
    fx.append(b"\n");
    for _ in 0..2 {
        assert_eq!(ask(&reader, &fx, None, 50).entries.len(), 1);
    }
    assert_eq!(reader.probe.long_reads.load(SeqCst), reads + 3);
}

/// How many long lines `reader` read while it answered this.
fn long_reads(reader: &HistoryReader, fx: &Fx, before: Option<u64>) -> usize {
    let start = reader.probe.long_reads.load(SeqCst);
    let _ = ask(reader, fx, before, 1);
    reader.probe.long_reads.load(SeqCst) - start
}

#[test]
fn pos_a_long_page_is_read_once_and_keyed_by_file_and_end() {
    let reader = HistoryReader::new();
    let of = |letter: &str| Fx::of(&[say(1), crowd([letter.repeat(3 * MIB / 2)])]);
    let (x, y) = (of("x"), of("y"));
    let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_765_800_001);
    for fx in [&x, &y] {
        let file = File::options().write(true).open(&fx.path).unwrap();
        file.set_modified(when).unwrap();
    }
    assert_eq!(x.size(), y.size());
    assert_eq!(long_reads(&reader, &x, None), 1);
    let read = reader.probe.bytes.load(SeqCst);
    assert_eq!(long_reads(&reader, &x, None), 0);
    // A kept page costs its window and nothing more.
    assert_eq!(reader.probe.bytes.load(SeqCst) - read, MIB);
    assert_eq!(long_reads(&reader, &y, None), 1);
    assert!(texts(&ask(&reader, &x, None, 1))[0].starts_with("xxx"));
    assert!(texts(&ask(&reader, &y, None, 1))[0].starts_with("yyy"));

    // The same file at another time is read again.
    let file = File::options().write(true).open(&x.path).unwrap();
    file.set_modified(when + Duration::from_secs(1)).unwrap();
    assert_eq!(long_reads(&reader, &x, None), 1);

    let lines: Vec<_> = (0..17).map(|_| bulky(MIB + 100)).collect();
    let fx = Fx::of(&lines);
    let mut ends = offsets(&lines)[1..].to_vec();
    ends.push(fx.size());
    let reader = HistoryReader::new();
    for &end in &ends {
        assert_eq!(long_reads(&reader, &fx, Some(end)), 1);
    }
    assert_eq!(long_reads(&reader, &fx, Some(ends[16])), 0);
    assert_eq!(long_reads(&reader, &fx, Some(ends[1])), 0);
    assert_eq!(long_reads(&reader, &fx, Some(ends[0])), 1);
}

/// Whether the second of two reads of the newest page read its long line again.
fn read_again(fx: &Fx) -> bool {
    let reader = HistoryReader::new();
    assert_eq!(long_reads(&reader, fx, None), 1);
    long_reads(&reader, fx, None) == 1
}

#[test]
fn neg_a_line_of_100_000_blocks_gives_its_last_500() {
    let lines = [say(1), numbered(100_000, false), say(2)];
    let at = offsets(&lines);
    let reader = HistoryReader::new();
    let fx = Fx::of(&lines);
    let start = Instant::now();
    let page = ask(&reader, &fx, Some(at[2]), 50);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(page.entries.len(), 500);
    assert_eq!(ids(&page)[0], id(at[1], 99_500));
    assert_eq!(ids(&page)[499], id(at[1], 99_999));
    assert_eq!((page.cut, page.next_before), (true, Some(at[1])));
    assert_eq!(texts(&ask(&reader, &fx, page.next_before, 50)), ["m0001"]);
    assert!(read_again(&Fx::of(&[say(1), numbered(100_000, false)])));
}

#[test]
fn neg_blocks_past_500_are_left_out_and_empty_ones_do_not_count() {
    let reader = HistoryReader::new();
    let exact = Fx::of(&[numbered(500, true)]);
    let page = ask(&reader, &exact, None, 50);
    assert_eq!((page.entries.len(), page.cut), (500, false));
    assert!(page.entries[0].entry().truncated);
    assert!(!read_again(&exact));

    let over = Fx::of(&[numbered(501, true)]);
    let page = ask(&reader, &over, None, 50);
    assert_eq!((page.entries.len(), page.cut), (500, true));
    assert_eq!(ids(&page)[0], id(0, 1));
    assert!(read_again(&over));

    let mut words: Vec<String> = vec![String::new(); 100_000];
    words.extend(["p", "q", "r"].map(str::to_owned));
    let sparse = Fx::of(&[crowd(words)]);
    let page = ask(&reader, &sparse, None, 50);
    assert_eq!(texts(&page), ["p", "q", "r"]);
    assert_eq!(ids(&page)[0], id(0, 100_000));
    assert!(!page.cut);
    assert!(!read_again(&sparse));

    // The cap is the line's, inside a window too.
    let short = Fx::of(&[numbered(600, false)]);
    let page = ask(&reader, &short, None, 50);
    assert_eq!((page.entries.len(), page.cut), (500, true));
}

#[test]
fn neg_a_long_page_cut_by_the_byte_limit_is_not_cached() {
    // 40 entries of 32 KiB are over 1 MiB of text, so the page is cut long before it is kept.
    let fx = Fx::of(&[full_blocks(40)]);
    let page = ask(&HistoryReader::new(), &fx, None, 50);
    assert!(page.cut);
    assert!(read_again(&fx));
}

#[test]
fn pos_a_page_stops_before_the_byte_limit() {
    let reader = HistoryReader::new();
    let lines: Vec<_> = (0..100).map(|_| full_blocks(1)).collect();
    let fx = Fx::of(&lines);
    let page = ask(&reader, &fx, None, 200);
    assert!(entry_bytes(&linked(&page)) <= PAGE_MAX);
    assert!(!page.cut);
    let first = 100 - page.entries.len();
    assert_eq!(page.next_before, Some(offsets(&lines)[first]));
    assert_eq!(walk(&reader, &fx, 200).0, firsts(&lines));

    // Three lines in one window: the oldest would pass the limit, so it waits.
    let lines: Vec<_> = (0..3).map(|_| full_blocks(10)).collect();
    let page = ask(&reader, &Fx::of(&lines), None, 200);
    assert_eq!((page.entries.len(), page.cut), (20, false));
    assert_eq!(page.next_before, Some(offsets(&lines)[1]));

    // A first line that alone passes it keeps its last entries that fit.
    for count in [29, 60] {
        let lines = [say(1), full_blocks(count)];
        let at = offsets(&lines)[1];
        let fx = Fx::of(&lines);
        let page = ask(&reader, &fx, None, 200);
        assert!(page.cut, "{count}");
        assert!(entry_bytes(&linked(&page)) <= PAGE_MAX);
        let first = count - page.entries.len();
        assert_eq!(ids(&page)[0], id(at, first));
        assert_eq!(ids(&page).last(), Some(&id(at, count - 1)));
        assert_eq!(page.next_before, Some(at));
        assert_eq!(texts(&ask(&reader, &fx, Some(at), 200)), ["m0001"]);
    }
}

#[test]
fn pos_a_page_of_calls_with_their_links_fits_a_frame() {
    let calls: Vec<Value> = (0..500)
        .map(|_| {
            json!({"type": "tool_use", "id": "toolu_1", "name": "Agent",
                "input": {"a": "x".repeat(1700)}})
        })
        .collect();
    let fx = Fx::of(&[line("assistant", &Value::Array(calls))]);
    let page = ask(&HistoryReader::new(), &fx, None, 200);
    assert!(page.cut && page.entries.len() > 400);
    let entries = linked(&page);
    assert!(entries.iter().all(|entry| entry.subagent.is_some()));
    assert!(entry_bytes(&entries) <= PAGE_MAX);
    let wire = HistoryPage {
        entries,
        next_before: Some(u64::MAX),
        cut: true,
    };
    let answer = Answer::Ok {
        id: u32::MAX,
        data: serde_json::to_value(wire).unwrap(),
    };
    let body = serde_json::to_vec(&answer).unwrap();
    assert!(body.len() <= usize::try_from(MAX_FRAME_BYTES).unwrap());
}

#[test]
fn pos_at_most_4_files_are_open_and_one_long_read_runs() {
    let long = Fx::of(&[say(1), bulky(3 * MIB / 2), say(2)]);
    let short = Fx::of(&many(100));
    let ends = long.size() - u64::try_from(say(2).len()).unwrap() - 1;
    let alone = HistoryReader::new();
    let want = [
        ids(&ask(&alone, &long, Some(ends), 5)),
        ids(&ask(&alone, &short, None, 5)),
    ];
    let reader = HistoryReader::new();
    reader.probe.meet.store(4, SeqCst);
    std::thread::scope(|scope| {
        let asked: Vec<_> = (0..16)
            .map(|n| {
                let (reader, long, short) = (&reader, &long, &short);
                scope.spawn(move || {
                    let page = if n % 2 == 0 {
                        ask(reader, long, Some(ends), 5)
                    } else {
                        ask(reader, short, None, 5)
                    };
                    (n % 2, ids(&page))
                })
            })
            .collect();
        for one in asked {
            let (kind, got) = one.join().unwrap();
            assert_eq!(got, want[kind]);
        }
    });
    assert_eq!(reader.probe.max_open.load(SeqCst), 4);
    assert_eq!(reader.probe.max_long.load(SeqCst), 1);
    assert_eq!(reader.probe.opens.load(SeqCst), 16);
    assert_eq!(reader.probe.open_now(), 0);
}

/// `change` happens to the file of the next page `reader` reads, right after its open.
fn after_open(reader: &HistoryReader, change: impl FnOnce() + Send + 'static) {
    *reader.probe.after_open.0.lock().unwrap() = Some(Box::new(change));
}

fn set_time(path: &Path, seconds: u64) {
    let file = File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

#[test]
fn neg_a_file_that_shrinks_after_its_open_is_unreadable() {
    let fx = Fx::of(&many(100));
    let reader = HistoryReader::new();
    let path = fx.path.clone();
    after_open(&reader, move || {
        let file = File::options().write(true).open(path).unwrap();
        file.set_len(10).unwrap();
    });
    let got = reader.page(&fx.path, &me(), &request(None, 50));
    assert_eq!(got.unwrap_err(), HistoryError::Unreadable);
}

#[test]
fn neg_a_long_page_of_a_file_that_grew_while_read_is_not_kept() {
    let fx = Fx::of(&[say(1), bulky(3 * MIB / 2)]);
    set_time(&fx.path, 1_765_800_001);
    let reader = HistoryReader::new();
    let path = fx.path.clone();
    after_open(&reader, move || {
        let mut file = File::options().append(true).open(&path).unwrap();
        file.write_all(&join(&[say(2)])).unwrap();
        drop(file);
        set_time(&path, 1_765_800_002);
    });
    let end = fx.size();
    let first = ids(&ask(&reader, &fx, None, 1));
    // The old time again: a page kept under it would be found now.
    set_time(&fx.path, 1_765_800_001);
    assert_eq!(long_reads(&reader, &fx, Some(end)), 1);
    assert_eq!(ids(&ask(&reader, &fx, Some(end), 1)), first);
}

#[cfg(unix)]
#[test]
fn pos_a_file_replaced_after_its_open_gives_the_page_of_the_old_one() {
    let fx = Fx::of(&[say(1), say(2)]);
    let other = Fx::of(&[say(7)]);
    let reader = HistoryReader::new();
    let (from, to) = (other.path.clone(), fx.path.clone());
    after_open(&reader, move || fs::rename(from, to).unwrap());
    assert_eq!(texts(&ask(&reader, &fx, None, 50)), ["m0001", "m0002"]);
    assert_eq!(texts(&ask(&reader, &fx, None, 50)), ["m0007"]);
}

fn refused(path: &Path) {
    let got = HistoryReader::new().page(path, &me(), &request(None, 50));
    assert_eq!(got.unwrap_err(), HistoryError::Unreadable, "{path:?}");
}

#[test]
fn neg_what_is_no_plain_file_is_unreadable() {
    let fx = Fx::of(&many(2));
    let folder = fx.path.parent().unwrap();
    refused(folder);
    refused(&folder.join("gone.jsonl"));
    fs::hard_link(&fx.path, folder.join("second")).unwrap();
    refused(&fx.path);
}

#[test]
fn neg_a_file_cut_under_the_reader_is_unreadable() {
    let fx = Fx::of(&many(100));
    let reader = HistoryReader::new();
    let mut source = reader.open(&fx.path, &me()).unwrap();
    let file = File::options().write(true).open(&fx.path).unwrap();
    file.set_len(10).unwrap();
    assert_eq!(source.exact(0, 100).unwrap_err(), HistoryError::Unreadable);
}

#[test]
fn neg_a_line_that_is_not_where_it_was_found_is_unreadable() {
    let fx = Fx::of(&many(3));
    let at = offsets(&many(3));
    let reader = HistoryReader::new();
    let mut source = reader.open(&fx.path, &me()).unwrap();
    assert!(whole_line(&mut source, at[1], at[2]).is_ok());
    // No newline before it, and a newline inside it.
    for (start, end) in [(at[1] + 1, at[2]), (at[1], fx.size())] {
        let got = whole_line(&mut source, start, end);
        assert_eq!(got.unwrap_err(), HistoryError::Unreadable, "{start} {end}");
    }
}

// Window boundaries.

#[test]
fn pos_a_line_of_exactly_a_window_is_read_alone() {
    let lines = [say(1), bulky(MIB), say(2)];
    let at = offsets(&lines);
    let reader = HistoryReader::new();
    let fx = Fx::of(&lines);
    let page = ask(&reader, &fx, Some(at[2]), 50);
    assert_eq!(ids(&page), [id(at[1], 0)]);
    assert_eq!(page.next_before, Some(at[1]));
    assert_eq!(reader.probe.long_reads.load(SeqCst), 1);
    assert_eq!(walk(&reader, &fx, 50).0, firsts(&lines));
}

#[test]
fn pos_a_line_at_the_start_of_a_window_is_on_the_page_before() {
    let lines = [say(1), bulky(MIB / 2), bulky(MIB / 2)];
    let at = offsets(&lines);
    let fx = Fx::of(&lines);
    assert_eq!(fx.size() - u64::try_from(MIB).unwrap(), at[1]);
    let reader = HistoryReader::new();
    let page = ask(&reader, &fx, None, 50);
    assert_eq!(ids(&page), [id(at[2], 0)]);
    assert_eq!(page.next_before, Some(at[2]));
    assert_eq!(walk(&reader, &fx, 50).0, firsts(&lines));
}

#[test]
fn neg_a_line_start_is_found_at_exactly_32_mib_back() {
    const SCAN_MAX: u64 = 32 * 1024 * 1024;
    // Lengths count the newline; one byte more and the start is not found.
    for (len, past) in [(SCAN_MAX, 0), (SCAN_MAX + 1, 1)] {
        let fx = Fx::of(&[say(1)]);
        let head = fx.size();
        let mut file = File::options().write(true).open(&fx.path).unwrap();
        file.set_len(head + len - 1).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        file.write_all(b"\n").unwrap();
        let page = ask(&HistoryReader::new(), &fx, None, 50);
        assert!(page.entries.is_empty());
        assert_eq!(page.next_before, Some(head + past), "{len}");
    }
}

// Pictures.

/// The first bytes of each type, padded to `len`.
fn magic(kind: ImageType, len: usize) -> Vec<u8> {
    let head: &[u8] = match kind {
        ImageType::Png => b"\x89PNG\r\n\x1a\n",
        ImageType::Jpeg => b"\xff\xd8\xff",
        ImageType::Gif => b"GIF89a",
        ImageType::Webp => b"RIFF\x00\x00\x00\x00WEBP",
    };
    let mut bytes = head.to_vec();
    bytes.resize(len.max(head.len()), 0);
    bytes
}

/// An image block of `kind` that holds `bytes`.
fn shot(kind: ImageType, bytes: &[u8]) -> Value {
    let media = format!(
        "image/{}",
        serde_json::to_value(kind).unwrap().as_str().unwrap()
    );
    picture(&media, &encode(bytes))
}

fn png(len: usize) -> Value {
    shot(ImageType::Png, &magic(ImageType::Png, len))
}

fn got(reader: &HistoryReader, fx: &Fx, at: &str) -> Result<Picture, PictureError> {
    reader.picture(&fx.path, &me(), &ImageRef::parse(at).unwrap())
}

/// A user line of `len` bytes, newline included, whose first block is `block`.
fn padded(block: &Value, len: usize) -> Vec<u8> {
    let bare = line("user", &json!([block, text("")])).len();
    let pad = "z".repeat(len - 1 - bare);
    line("user", &json!([block, text(&pad)]))
}

#[test]
fn pos_a_picture_by_its_ref() {
    let reader = HistoryReader::new();
    for kind in [
        ImageType::Png,
        ImageType::Jpeg,
        ImageType::Gif,
        ImageType::Webp,
    ] {
        let bytes = magic(kind, 100);
        let fx = Fx::of(&[line("user", &json!([shot(kind, &bytes)]))]);
        let want = Picture { kind, bytes };
        assert_eq!(got(&reader, &fx, "0:0"), Ok(want), "{kind:?}");
    }

    let part = png(40);
    let lines = [
        say(1),
        line(
            "user",
            &json!([text("see"), result(&json!([text("a"), part]))]),
        ),
    ];
    let at = offsets(&lines)[1];
    let fx = Fx::of(&lines);
    assert_eq!(
        got(&reader, &fx, &format!("{at}:1.1")).unwrap().bytes,
        magic(ImageType::Png, 40)
    );
    let first = Fx::of(&[line("user", &json!([result(&json!([text("a"), png(9)]))]))]);
    assert_eq!(got(&reader, &first, "0:0.1").unwrap().bytes.len(), 9);

    // A line longer than a window.
    let long = [say(1), line("assistant", &json!([png(2 * MIB)])), say(2)];
    let at = offsets(&long)[1];
    let fx = Fx::of(&long);
    assert_eq!(
        got(&reader, &fx, &format!("{at}:0")).unwrap().bytes,
        magic(ImageType::Png, 2 * MIB)
    );

    // A last line without its newline.
    let mut bytes = join(&[say(1)]);
    let start = bytes.len();
    bytes.extend(line("user", &json!([png(20)])));
    let fx = Fx::new(&bytes);
    assert_eq!(
        got(&reader, &fx, &format!("{start}:0"))
            .unwrap()
            .bytes
            .len(),
        20
    );

    // Exactly the most bytes, and a line of exactly 16 MiB.
    let max = usize::try_from(IMAGE_MAX).unwrap();
    let fx = Fx::of(&[line("user", &json!([png(max)]))]);
    assert_eq!(got(&reader, &fx, "0:0").unwrap().bytes.len(), max);
    let fx = Fx::of(&[padded(&png(30), LINE_MAX)]);
    assert_eq!(got(&reader, &fx, "0:0").unwrap().bytes.len(), 30);
}

#[test]
fn neg_the_debug_of_a_picture_holds_no_bytes() {
    let shown = format!(
        "{:?}",
        Picture {
            kind: ImageType::Png,
            bytes: b"secretbytes".to_vec(),
        }
    );
    assert!(shown.contains("Png") && shown.contains("11"), "{shown}");
    assert!(!shown.contains("115, 101"), "{shown}");
}

#[test]
fn neg_a_ref_that_names_no_picture() {
    let image = png(20);
    let lines = [
        line("user", &json!([image])),
        line(
            "user",
            &json!([text("t"), result(&json!([text("a"), image]))]),
        ),
        line("summary", &json!([image])),
        line("user", &json!("words")),
        b"{".to_vec(),
    ];
    let at = offsets(&lines);
    let reader = HistoryReader::new();
    let fx = Fx::of(&lines);
    for r in [
        format!("{}:0", fx.size()),
        format!("{}:0", fx.size() + 100),
        "5:0".to_owned(),
        format!("{}:0", at[1] - 1),
        "0:1".to_owned(),
        "0:0.0".to_owned(),
        format!("{}:0", at[1]),
        format!("{}:1", at[1]),
        format!("{}:1.0", at[1]),
        format!("{}:1.2", at[1]),
        format!("{}:0.1", at[1]),
        format!("{}:0", at[2]),
        format!("{}:0", at[3]),
        format!("{}:0", at[4]),
    ] {
        assert_eq!(got(&reader, &fx, &r), Err(PictureError::NotThere), "{r}");
    }
    let gone = Fx::of(&[]);
    fs::remove_file(&gone.path).unwrap();
    assert_eq!(got(&reader, &gone, "0:0"), Err(PictureError::NotThere));
}

#[test]
fn neg_a_forged_picture() {
    let jpeg = magic(ImageType::Jpeg, 20);
    let over = usize::try_from(IMAGE_MAX).unwrap() + 1;
    let not_image = [
        picture("image/svg+xml", &encode(b"<svg/>")),
        picture("image/bmp", "AAAA"),
        json!({"type": "image", "source": {"type": "url", "url": "x"}}),
        json!({"type": "image"}),
        json!({"type": "image",
            "source": {"type": "base64", "media_type": "image/png", "data": 7}}),
        picture("image/png", "@@@@"),
        picture("image/png", "AAA"),
        picture("image/png", &encode(&jpeg)),
        picture("image/png", ""),
    ];
    let too_large = [picture("image/png", &"A".repeat(B64_MAX + 4)), png(over)];
    let reader = HistoryReader::new();
    for (blocks, want) in [
        (&not_image[..], PictureError::NotImage),
        (&too_large[..], PictureError::TooLarge),
    ] {
        for block in blocks {
            let fx = Fx::of(&[line("user", &json!([block]))]);
            let shown: String = block.to_string().chars().take(120).collect();
            assert_eq!(got(&reader, &fx, "0:0"), Err(want), "{shown}");
        }
    }
    let fx = Fx::of(&[padded(&png(30), LINE_MAX + 1)]);
    assert_eq!(got(&reader, &fx, "0:0"), Err(PictureError::TooLarge));
}

/// When a wait has failed, far past what a loaded machine takes.
const DEADLINE: Duration = Duration::from_secs(60);

/// `count` results, each within [`DEADLINE`] of the one before.
fn within<T>(from: &Receiver<T>, count: usize) -> Vec<T> {
    (0..count)
        .map(|_| from.recv_timeout(DEADLINE).unwrap())
        .collect()
}

#[test]
fn pos_queued_pictures_do_not_hold_up_a_page() {
    let reader = Arc::new(HistoryReader::new());
    let fx = Arc::new(Fx::of(&[say(1), line("user", &json!([png(30)]))]));
    let at = fx.size() - u64::try_from(line("user", &json!([png(30)])).len()).unwrap() - 1;
    let (held, holding) = mpsc::channel();
    let (go, going) = mpsc::channel::<()>();
    after_open(&reader, move || {
        held.send(()).unwrap();
        // Longer than the page is waited for, so that a page that waits for a picture fails.
        let _ = going.recv_timeout(DEADLINE * 2);
    });
    let (done, pictures) = mpsc::channel();
    for _ in 0..4 {
        let (reader, fx, done) = (reader.clone(), fx.clone(), done.clone());
        std::thread::spawn(move || {
            let picture = got(&reader, &fx, &format!("{at}:0"));
            done.send(picture.map(|picture| picture.bytes.len()))
                .unwrap();
        });
    }
    holding.recv_timeout(DEADLINE).unwrap();
    let deadline = Instant::now() + DEADLINE;
    while reader.pictures.waiting() < 3 {
        assert!(Instant::now() < deadline, "the pictures did not queue");
        std::thread::yield_now();
    }

    let (paged, page) = mpsc::channel();
    let (r, f) = (reader.clone(), fx.clone());
    std::thread::spawn(move || paged.send(ids(&ask(&r, &f, None, 50))).unwrap());
    assert_eq!(within(&page, 1)[0].len(), 2);
    assert!(pictures.try_recv().is_err(), "a picture ended first");
    go.send(()).unwrap();
    assert_eq!(within(&pictures, 4), [Ok(30), Ok(30), Ok(30), Ok(30)]);
    assert!(reader.probe.max_open.load(SeqCst) <= 4);

    // Two pictures and four long pages at once.
    let long_line = bulky(3 * MIB / 2);
    let lines = vec![long_line; 4];
    let mut ends = offsets(&lines)[1..].to_vec();
    let long = Arc::new(Fx::of(&lines));
    ends.push(long.size());
    let shots = Arc::new(Fx::of(&[line("user", &json!([png(2 * MIB)]))]));
    let reader = Arc::new(HistoryReader::new());
    reader.probe.meet.store(4, SeqCst);
    let (done, finished) = mpsc::channel();
    for n in 0..6 {
        let (reader, long, shots, done) =
            (reader.clone(), long.clone(), shots.clone(), done.clone());
        let end = ends.get(n).copied();
        std::thread::spawn(move || {
            let ok = match end {
                Some(end) => ask(&reader, &long, Some(end), 5).entries.len() == 1,
                None => got(&reader, &shots, "0:0").is_ok(),
            };
            done.send(ok).unwrap();
        });
    }
    assert_eq!(within(&finished, 6), [true; 6]);
    assert_eq!(reader.probe.max_long.load(SeqCst), 1);
    assert_eq!(reader.probe.max_open.load(SeqCst), 4);
    assert_eq!(reader.probe.open_now(), 0);
}
