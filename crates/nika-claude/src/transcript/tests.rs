//! The transcript index and the facts of the head and the tail, over a synthetic Claude folder.
//! Over 400 lines: all cases of one module, which share their fixtures.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use nika_kernel::ids::{ModelId, SessionId};
use nika_kernel::view::Speaker;
use nika_platform::private_fs::FsError;
use nika_platform::user::{Owner, current_owner};
use serde_json::{Value, json};

use super::context::TOKENS_MAX;
use super::lines::objects;
use super::{
    CACHE_SLACK, ContextSize, Ends, Facts, FactsCache, HEAD_BYTES, LastTurn, TAIL_BYTES,
    TranscriptFile, TranscriptIndex, index_transcripts, read_facts,
};
use crate::testing::{ClaudeFixture, S1, S2, S3};

/// The first and last moment of [`talk`], Unix milliseconds.
const T0: u64 = 1_765_800_000_000;
const T9: u64 = T0 + 9_000;

fn me() -> Owner {
    current_owner().unwrap()
}

fn index(f: &ClaudeFixture) -> TranscriptIndex {
    index_transcripts(&f.dir())
}

/// The listed file of `id`.
fn listed(f: &ClaudeFixture, id: &str) -> TranscriptFile {
    index(f)
        .files
        .remove(&SessionId::parse(id).unwrap())
        .unwrap()
}

/// The facts of a transcript of S1 that holds `lines`.
fn facts_of(lines: &[Value]) -> Facts {
    let f = ClaudeFixture::new();
    let _ = f.transcript("demo", S1, lines);
    read_facts(&listed(&f, S1), &me()).unwrap()
}

/// The facts of a transcript of S1 that holds `bytes`, and how many ranges were read.
fn facts_and_reads(bytes: &[u8]) -> (Facts, u32) {
    let f = ClaudeFixture::new();
    f.raw(&format!("projects/demo/{S1}.jsonl"), bytes);
    let mut ends = Ends::open(&listed(&f, S1).path, &me()).unwrap();
    let facts = ends.facts().unwrap();
    (facts, ends.reads)
}

fn line(value: &Value) -> Vec<u8> {
    format!("{value}\n").into_bytes()
}

fn user(cwd: &str, at: &str) -> Value {
    json!({"type": "user", "cwd": cwd, "gitBranch": "main", "version": "2.1.0", "timestamp": at})
}

fn assistant(model: &str, at: &str) -> Value {
    json!({"type": "assistant", "message": {"model": model}, "timestamp": at})
}

fn ai_title(text: &str) -> Value {
    json!({"type": "ai-title", "aiTitle": text})
}

/// A conversation with every fact.
fn talk() -> Vec<Value> {
    vec![
        user("/work/demo", "2025-12-15T12:00:00Z"),
        ai_title("Ai name"),
        json!({"type": "custom-title", "customTitle": "My name"}),
        json!({"type": "last-prompt", "lastPrompt": "go"}),
        json!({"type": "bridge-session", "bridgeSessionId": "cse_abc"}),
        assistant("claude-sonnet-5-6", "2025-12-15T12:00:09Z"),
    ]
}

/// A line of at least `bytes` bytes that holds nothing nika reads.
fn filler_line(bytes: usize) -> Vec<u8> {
    line(&json!({"type": "tool", "pad": "x".repeat(bytes)}))
}

/// Short lines of filler, at least `bytes` in all.
fn filler(bytes: usize) -> Vec<u8> {
    let one = filler_line(1024);
    let mut out = Vec::new();
    while out.len() < bytes {
        out.extend_from_slice(&one);
    }
    out
}

fn set_mtime(path: &Path, seconds: u64) {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

fn keys(index: &TranscriptIndex) -> Vec<&str> {
    index.files.keys().map(SessionId::as_str).collect()
}

#[test]
fn pos_the_index_lists_uuid_files_by_session() {
    let f = ClaudeFixture::new();
    let a = f.transcript("one", S1, &[ai_title("a")]);
    let b = f.transcript("two", S2, &[ai_title("bb")]);
    set_mtime(&a, 1_000);
    set_mtime(&b, 2_000);

    let index = index(&f);

    assert!(index.readable);
    assert_eq!(keys(&index), [S1, S2]);
    for (id, path, mtime_ms) in [(S1, a, 1_000_000), (S2, b, 2_000_000)] {
        let session = SessionId::parse(id).unwrap();
        let file = &index.files[&session];
        assert_eq!(
            file,
            &TranscriptFile {
                session: session.clone(),
                size: fs::metadata(&path).unwrap().len(),
                path,
                mtime_ms,
            }
        );
    }
}

#[test]
fn neg_other_names_links_and_nested_files_are_not_listed() {
    let f = ClaudeFixture::new();
    let lettered = "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA";
    for name in [
        "x.jsonl",
        &format!("{lettered}.jsonl"),
        &format!("{S1}.jsonl.bak"),
        S2,
    ] {
        f.raw(&format!("projects/demo/{name}"), b"{}\n");
    }
    f.raw(
        &format!("projects/demo/{S1}/subagents/agent-1.jsonl"),
        b"{}\n",
    );
    // A folder with the name of a transcript, and a transcript beside the slug folders.
    f.raw(&format!("projects/demo/{S3}.jsonl/x"), b"{}\n");
    f.raw(&format!("projects/{S2}.jsonl"), b"{}\n");

    let index = index(&f);

    assert_eq!(keys(&index), [""; 0]);
    assert!(index.readable);
}

#[cfg(unix)]
#[test]
fn neg_a_linked_slug_folder_and_a_linked_file_are_not_listed() {
    use std::os::unix::fs::symlink;

    let f = ClaudeFixture::new();
    let elsewhere = f.raw(&format!("elsewhere/{S1}.jsonl"), b"{}\n");
    let projects = f.dir().projects();
    fs::create_dir_all(projects.join("demo")).unwrap();
    symlink(elsewhere.parent().unwrap(), projects.join("linked")).unwrap();
    symlink(
        &elsewhere,
        projects.join("demo").join(format!("{S2}.jsonl")),
    )
    .unwrap();

    assert_eq!(keys(&index(&f)), [""; 0]);
}

#[test]
fn pos_of_two_files_with_one_id_the_newer_wins() {
    for (older, newer) in [("aaa", "bbb"), ("bbb", "aaa")] {
        let f = ClaudeFixture::new();
        let old = f.transcript(older, S1, &[ai_title("old")]);
        let new = f.transcript(newer, S1, &[ai_title("new")]);
        set_mtime(&old, 1_000);
        set_mtime(&new, 2_000);

        assert_eq!(listed(&f, S1).path, new, "{newer}");
    }
}

#[test]
fn neg_a_missing_projects_folder_is_empty_and_not_readable() {
    let f = ClaudeFixture::new();

    let index = index(&f);

    assert!(index.files.is_empty());
    assert!(!index.readable);
}

#[cfg(unix)]
#[test]
fn neg_an_unlistable_slug_folder_makes_the_index_unreadable_and_the_others_stay() {
    use std::os::unix::fs::PermissionsExt;

    let f = ClaudeFixture::new();
    let _ = f.transcript("open", S1, &[ai_title("a")]);
    let shut = f.transcript("shut", S2, &[ai_title("b")]);
    let folder = shut.parent().unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o000)).unwrap();
    // Root lists it all the same: then there is nothing to test.
    let listable = fs::read_dir(folder).is_ok();

    let index = index(&f);
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();

    if !listable {
        assert!(!index.readable);
        assert_eq!(keys(&index), [S1]);
    }
}

#[test]
fn pos_facts_of_a_small_file() {
    assert_eq!(
        facts_of(&talk()),
        Facts {
            cwd: Some("/work/demo".into()),
            git_branch: Some("main".into()),
            version: Some("2.1.0".into()),
            ai_title: Some("Ai name".into()),
            custom_title: Some("My name".into()),
            last_prompt: Some("go".into()),
            bridge: Some("cse_abc".into()),
            model: Some("claude-sonnet-5-6".into()),
            started_at: Some(T0),
            last_at: Some(T9),
            has_conversation: true,
            context: None,
            last_turn: Some(LastTurn {
                by: Speaker::Assistant,
                at: T9
            }),
        }
    );
}

#[test]
fn pos_the_first_cwd_and_the_last_of_every_other_value_win() {
    let facts = facts_of(&[
        user("/work/first", "2025-12-15T12:00:00Z"),
        ai_title("one"),
        user("/work/second", "2025-12-15T12:00:09Z"),
        ai_title("two"),
    ]);
    assert_eq!(facts.cwd.as_deref(), Some("/work/first"));
    assert_eq!(facts.ai_title.as_deref(), Some("two"));
    assert_eq!((facts.started_at, facts.last_at), (Some(T0), Some(T9)));
}

#[test]
fn neg_a_title_only_file_has_no_conversation_and_no_cwd() {
    assert_eq!(
        facts_of(&[ai_title("x")]),
        Facts {
            ai_title: Some("x".into()),
            ..Facts::default()
        }
    );
}

#[test]
fn neg_a_value_of_another_line_type_an_empty_one_and_another_json_type_are_no_value() {
    let facts = facts_of(&[
        json!({"type": "user", "cwd": "", "gitBranch": 7, "version": null, "timestamp": "today",
            "aiTitle": "a", "customTitle": "b", "lastPrompt": "c", "bridgeSessionId": "cse_abc",
            "message": {"model": "claude-sonnet-5-6"}}),
        ai_title(""),
    ]);
    assert_eq!(
        facts,
        Facts {
            has_conversation: true,
            ..Facts::default()
        }
    );
}

/// A line that gives the fact of `key`.
fn holding(key: &str, value: &str) -> Value {
    match key {
        "aiTitle" => ai_title(value),
        "customTitle" => json!({"type": "custom-title", key: value}),
        "lastPrompt" => json!({"type": "last-prompt", key: value}),
        "bridgeSessionId" => json!({"type": "bridge-session", key: value}),
        "model" => json!({"type": "assistant", "message": {key: value}}),
        _ => json!({"type": "user", key: value}),
    }
}

/// The fact that `key` gives.
fn fact<'a>(facts: &'a Facts, key: &str) -> Option<&'a str> {
    match key {
        "aiTitle" => &facts.ai_title,
        "customTitle" => &facts.custom_title,
        "lastPrompt" => &facts.last_prompt,
        "bridgeSessionId" => &facts.bridge,
        "model" => &facts.model,
        "cwd" => &facts.cwd,
        "gitBranch" => &facts.git_branch,
        "version" => &facts.version,
        _ => unreachable!("{key}"),
    }
    .as_deref()
}

/// The facts that are texts to read, and those that are compared or used as names.
const TEXTS: [&str; 3] = ["aiTitle", "customTitle", "lastPrompt"];
const NAMES: [&str; 5] = ["cwd", "gitBranch", "version", "bridgeSessionId", "model"];

#[test]
fn neg_a_text_is_cut_to_4096_bytes() {
    let full = "x".repeat(4096);
    let over = format!("{full}y");
    for key in TEXTS {
        for value in [&full, &over] {
            let facts = facts_of(&[holding(key, value)]);
            assert_eq!(fact(&facts, key), Some(full.as_str()), "{key}");
        }
    }
}

#[test]
fn neg_a_text_is_cut_before_a_character_the_limit_would_split() {
    let start = "x".repeat(4095);
    // Two bytes, then four: each would end past byte 4096.
    for last in ["\u{e9}", "\u{1f600}"] {
        for key in TEXTS {
            let facts = facts_of(&[holding(key, &format!("{start}{last}"))]);
            assert_eq!(fact(&facts, key), Some(start.as_str()), "{key}");
        }
    }
    // One that ends at byte 4096 stays.
    let fits = format!("{}\u{e9}", "x".repeat(4094));
    let facts = facts_of(&[holding("aiTitle", &fits)]);
    assert_eq!(facts.ai_title.as_deref(), Some(fits.as_str()));
}

#[test]
fn neg_a_name_over_4096_bytes_is_no_value() {
    let full = "x".repeat(4096);
    let over = format!("{full}y");
    for key in NAMES {
        let facts = facts_of(&[holding(key, &full)]);
        assert_eq!(fact(&facts, key), Some(full.as_str()), "{key}");
        let facts = facts_of(&[holding(key, &over)]);
        assert_eq!(fact(&facts, key), None, "{key}");
    }
}

#[test]
fn neg_a_name_over_4096_bytes_leaves_an_earlier_one_in_place() {
    let over = "x".repeat(4097);
    for key in NAMES {
        // The last value wins, except for `cwd`, where the first one does.
        let (first, second) = if key == "cwd" {
            (over.as_str(), "kept")
        } else {
            ("kept", over.as_str())
        };
        let facts = facts_of(&[holding(key, first), holding(key, second)]);
        assert_eq!(fact(&facts, key), Some("kept"), "{key}");
    }
    // The same when the head holds the usable one and the tail the long one.
    let mut bytes = line(&holding("gitBranch", "kept"));
    bytes.extend(filler(1024 * 1024));
    bytes.extend(line(&holding("gitBranch", &over)));
    let (facts, _) = facts_and_reads(&bytes);
    assert_eq!(facts.git_branch.as_deref(), Some("kept"));
}

#[test]
fn pos_a_large_file_is_read_at_its_two_ends_only() {
    let mut bytes = line(&user("/work/demo", "2025-12-15T12:00:00Z"));
    bytes.extend(filler(512 * 1024));
    bytes.extend(line(&ai_title("in the middle")));
    bytes.extend(filler(512 * 1024));
    bytes.extend(line(&assistant(
        "claude-sonnet-5-6",
        "2025-12-15T12:00:09Z",
    )));

    let (facts, reads) = facts_and_reads(&bytes);

    assert_eq!(facts.cwd.as_deref(), Some("/work/demo"));
    assert_eq!(facts.model.as_deref(), Some("claude-sonnet-5-6"));
    assert_eq!(facts.ai_title, None);
    assert_eq!((facts.started_at, facts.last_at), (Some(T0), Some(T9)));
    assert_eq!(reads, 2);
}

#[test]
fn pos_a_file_of_at_most_both_ends_is_read_once_and_whole() {
    let limit = usize::try_from(HEAD_BYTES + TAIL_BYTES).unwrap();
    for (size, reads) in [(limit, 1), (limit + 1, 2)] {
        // A file of exactly `size` bytes: a line, one long blank line, and a last line.
        let last = line(&ai_title("last"));
        let mut bytes = line(&user("/work/demo", "2025-12-15T12:00:00Z"));
        bytes.resize(size - last.len() - 1, b' ');
        bytes.push(b'\n');
        bytes.extend(last);
        assert_eq!(bytes.len(), size);

        let (facts, read) = facts_and_reads(&bytes);

        assert_eq!(read, reads, "{size}");
        assert_eq!(facts.cwd.as_deref(), Some("/work/demo"), "{size}");
        assert_eq!(facts.ai_title.as_deref(), Some("last"), "{size}");
    }
}

#[test]
fn pos_a_tail_inside_one_huge_line_widens_once() {
    let mut start = line(&user("/work/demo", "2025-12-15T12:00:00Z"));
    start.extend(line(&assistant("claude-head-1", "2025-12-15T12:00:00Z")));
    start.extend(filler(3 * 1024 * 1024));

    // The last complete line is 300 KiB: the tail is inside it, the wide tail holds it.
    let mut bytes = start.clone();
    bytes.extend(line(
        &json!({"type": "assistant", "message": {"model": "claude-wide-1"},
        "timestamp": "2025-12-15T12:00:09Z", "pad": "x".repeat(300 * 1024)}),
    ));
    let (facts, reads) = facts_and_reads(&bytes);
    assert_eq!(facts.model.as_deref(), Some("claude-wide-1"));
    assert_eq!(facts.last_at, Some(T9));
    assert_eq!(reads, 3);

    // A last line of 3 MiB: neither tail holds a line, so the head gives the facts.
    let mut bytes = start;
    bytes.extend(line(&assistant("claude-far-1", "2025-12-15T12:00:05Z")));
    bytes.extend(filler_line(3 * 1024 * 1024));
    let (facts, reads) = facts_and_reads(&bytes);
    assert_eq!(facts.cwd.as_deref(), Some("/work/demo"));
    assert_eq!(facts.model.as_deref(), Some("claude-head-1"));
    assert_eq!(reads, 3);
}

#[test]
fn pos_a_fact_the_tail_lacks_comes_from_the_first_value_of_the_head() {
    let mut bytes = line(&ai_title("first"));
    bytes.extend(line(&ai_title("second")));
    bytes.extend(filler(1024 * 1024));
    bytes.extend(line(&user("/work/late", "2025-12-15T12:00:09Z")));

    let (facts, _) = facts_and_reads(&bytes);

    assert_eq!(facts.ai_title.as_deref(), Some("first"));
    // The head holds no cwd and no time, so the tail gives them.
    assert_eq!(facts.cwd.as_deref(), Some("/work/late"));
    assert_eq!(facts.started_at, Some(T9));
}

#[test]
fn neg_corrupt_lines_and_a_synthetic_model_are_ignored() {
    let mut bytes = line(&assistant("claude-real-1", "2025-12-15T12:00:00Z"));
    bytes.extend_from_slice(b"{\n7\n\n[1]\n\xff\xfe\n");
    bytes.extend_from_slice("[".repeat(100_000).as_bytes());
    bytes.push(b'\n');
    bytes.extend(line(&assistant("<synthetic>", "2025-12-15T12:00:09Z")));
    bytes.extend_from_slice(b"{\"type\":\"assistant\",\"message\":{\"model\":\"claude-half");

    let (facts, _) = facts_and_reads(&bytes);

    assert_eq!(facts.model.as_deref(), Some("claude-real-1"));
    assert_eq!(facts.last_at, Some(T9));
}

#[test]
fn pos_objects_reads_one_object_per_line() {
    let bytes = b"{\"a\":1}\n\n{\"b\":2}";
    let names = |cut_start, cut_end| -> Vec<String> {
        objects(bytes, cut_start, cut_end)
            .iter()
            .flat_map(|line| line.keys().cloned())
            .collect()
    };
    assert_eq!(names(false, false), ["a", "b"]);
    assert_eq!(names(true, false), ["b"]);
    assert_eq!(names(false, true), ["a"]);
    assert_eq!(names(true, true), [""; 0]);
}

#[test]
fn neg_objects_of_nothing_and_of_lines_that_are_no_object() {
    for bytes in [&b""[..], b"\n", b"7\n\"x\"\n[{}]\nnull\n{\"a\":", b"\xff"] {
        assert!(objects(bytes, false, false).is_empty(), "{bytes:?}");
        assert!(objects(bytes, true, true).is_empty(), "{bytes:?}");
    }
    // A window that ends at a line end loses no whole line to `cut_end`.
    assert_eq!(objects(b"{\"a\":1}\n", false, true).len(), 1);
}

#[test]
fn pos_the_cache_reads_an_unchanged_file_once() {
    let f = ClaudeFixture::new();
    let path = f.transcript("demo", S1, &[ai_title("one")]);
    let mut cache = FactsCache::new();
    set_mtime(&path, 1_000);
    let file = listed(&f, S1);

    let first = cache.facts(&file, &me()).unwrap();
    let again = cache.facts(&file, &me()).unwrap();
    assert!(Arc::ptr_eq(&first, &again));

    File::options()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(&line(&ai_title("two")))
        .unwrap();
    // Only the size tells the two apart.
    set_mtime(&path, 1_000);
    let grown = cache.facts(&listed(&f, S1), &me()).unwrap();
    assert!(!Arc::ptr_eq(&first, &grown));
    assert_eq!(grown.ai_title.as_deref(), Some("two"));
}

#[test]
fn neg_another_mtime_or_path_is_no_hit() {
    let f = ClaudeFixture::new();
    let path = f.transcript("aaa", S1, &[ai_title("one")]);
    set_mtime(&path, 1_000);
    let mut cache = FactsCache::new();
    let first = cache.facts(&listed(&f, S1), &me()).unwrap();

    set_mtime(&path, 2_000);
    let touched = cache.facts(&listed(&f, S1), &me()).unwrap();
    assert!(!Arc::ptr_eq(&first, &touched));

    let moved = f.transcript("bbb", S1, &[ai_title("two")]);
    set_mtime(&moved, 3_000);
    let other = cache.facts(&listed(&f, S1), &me()).unwrap();
    assert_eq!(other.ai_title.as_deref(), Some("two"));
}

/// `count` transcripts of their own sessions, listed.
fn many(f: &ClaudeFixture, count: u8) -> Vec<TranscriptFile> {
    for n in 0..count {
        let mut bytes = [0; 16];
        bytes[0] = n;
        let id = SessionId::from_random(bytes);
        let _ = f.transcript("demo", id.as_str(), &[ai_title("x")]);
    }
    index(f).files.into_values().collect()
}

/// Reads every file through `cache` and gives how many it holds after.
fn fill(cache: &mut FactsCache, files: &[TranscriptFile]) -> usize {
    for file in files {
        cache.facts(file, &me()).unwrap();
    }
    // Only `files` were read, so these are all it can hold.
    let kept = files
        .iter()
        .filter(|file| cache.held.get(&file.path).is_some());
    kept.count()
}

#[test]
fn pos_the_cache_holds_the_files_on_disk_plus_64() {
    assert_eq!(CACHE_SLACK, 64);
    let f = ClaudeFixture::new();
    let files = many(&f, 100);

    let mut cache = FactsCache::new();
    cache.keep_for(3);
    assert_eq!(fill(&mut cache, &files[..80]), 67);

    let mut cache = FactsCache::new();
    cache.keep_for(100);
    assert_eq!(fill(&mut cache, &files), 100);
}

#[test]
fn neg_facts_of_a_link_a_hard_link_and_a_gone_file_are_errors() {
    let f = ClaudeFixture::new();
    let real: PathBuf = f.transcript("demo", S1, &[ai_title("x")]);
    let folder = real.parent().unwrap();
    let file = |path: PathBuf| TranscriptFile {
        session: SessionId::parse(S2).unwrap(),
        path,
        mtime_ms: 0,
        size: 0,
    };
    let mut cache = FactsCache::new();

    let gone = file(folder.join("gone"));
    assert!(matches!(read_facts(&gone, &me()), Err(FsError::Io(_))));
    assert!(cache.facts(&gone, &me()).is_err());

    #[cfg(unix)]
    {
        let link = folder.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(matches!(read_facts(&file(link), &me()), Err(FsError::Link)));
    }

    let hard = folder.join("hard");
    fs::hard_link(&real, &hard).unwrap();
    assert!(read_facts(&file(hard), &me()).is_err());
    assert!(cache.facts(&file(real.clone()), &me()).is_err());
    // The only two paths the cache was asked for.
    for path in [gone.path, real] {
        assert!(cache.held.get(&path).is_none(), "{path:?}");
    }
}

const SONNET: &str = "claude-sonnet-5-6";
const HAIKU: &str = "claude-haiku-4-5";

/// An assistant line with `model` and `usage`.
fn a(model: &str, usage: &Value) -> Value {
    json!({"type": "assistant", "message": {"model": model, "usage": usage},
        "timestamp": "2025-12-15T12:00:05Z"})
}

/// A `compact_boundary` line with `postTokens` `v`.
fn boundary(v: &Value) -> Value {
    json!({"type": "system", "subtype": "compact_boundary", "compactMetadata": {"postTokens": v}})
}

fn input(tokens: u64) -> Value {
    json!({"input_tokens": tokens})
}

fn sized(tokens: u64, model: &str) -> ContextSize {
    ContextSize {
        tokens,
        model: Some(ModelId::parse(model).unwrap()),
    }
}

fn context_of(lines: &[Value]) -> Option<ContextSize> {
    facts_of(lines).context
}

#[test]
fn pos_tokens_are_input_plus_both_cache_counts_of_the_last_reply() {
    let usage = json!({"input_tokens": 10, "cache_read_input_tokens": 200,
        "cache_creation_input_tokens": 3_000, "output_tokens": 9_999});
    assert_eq!(
        context_of(&[a(HAIKU, &input(1)), a(SONNET, &usage)]),
        Some(sized(3_210, SONNET))
    );
}

#[test]
fn pos_a_missing_or_null_count_is_0_and_the_cap_is_accepted() {
    assert_eq!(context_of(&[a(SONNET, &json!({}))]), Some(sized(0, SONNET)));
    let nulls = json!({"input_tokens": 7, "cache_read_input_tokens": null,
        "cache_creation_input_tokens": null});
    assert_eq!(context_of(&[a(SONNET, &nulls)]), Some(sized(7, SONNET)));
    assert_eq!(TOKENS_MAX, 10_000_000);
    assert_eq!(
        context_of(&[a(SONNET, &input(10_000_000))]),
        Some(sized(10_000_000, SONNET))
    );
}

#[test]
fn pos_a_synthetic_reply_is_passed_over() {
    let lines = [a(SONNET, &input(5)), a("<synthetic>", &input(0))];
    assert_eq!(context_of(&lines), Some(sized(5, SONNET)));
}

#[test]
fn neg_a_malformed_count_gives_no_size_and_no_fall_back() {
    for bad in [json!("1"), json!(1.5), json!(-1), json!(10_000_001)] {
        let last = a(SONNET, &json!({"input_tokens": bad}));
        assert_eq!(context_of(&[a(SONNET, &input(5)), last]), None, "{bad}");
    }
    let over = json!({"input_tokens": TOKENS_MAX, "cache_read_input_tokens": 1});
    let absent = json!({"type": "assistant", "message": {"model": SONNET}});
    for last in [a(SONNET, &over), a(SONNET, &json!([])), absent] {
        assert_eq!(
            context_of(&[a(SONNET, &input(5)), last.clone()]),
            None,
            "{last}"
        );
    }
}

#[test]
fn pos_a_boundary_after_the_last_reply_gives_its_post_tokens() {
    for post in [0, 12_000, 10_000_000] {
        let lines = [a(SONNET, &input(5)), boundary(&json!(post))];
        assert_eq!(context_of(&lines), Some(sized(post, SONNET)), "{post}");
    }
    // No reply in the tail: the reply lies in the head, which gives the transcript's model.
    let mut bytes = line(&a(SONNET, &input(5)));
    bytes.extend(filler(400 * 1024));
    bytes.extend(line(&boundary(&json!(12_000))));
    assert_eq!(
        facts_and_reads(&bytes).0.context,
        Some(sized(12_000, SONNET))
    );
}

#[test]
fn neg_a_bad_boundary_is_no_size_and_an_earlier_one_changes_nothing() {
    let reply = a(SONNET, &input(5));
    for bad in [json!("12"), json!(-1), json!(1.5), json!(10_000_001)] {
        assert_eq!(context_of(&[reply.clone(), boundary(&bad)]), None, "{bad}");
    }
    let bare = json!({"type": "system", "subtype": "compact_boundary"});
    assert_eq!(context_of(&[reply.clone(), bare]), None);

    let before = [boundary(&json!(9)), reply.clone()];
    assert_eq!(context_of(&before), Some(sized(5, SONNET)));
    let other = json!({"type": "system", "subtype": "x", "compactMetadata": {"postTokens": 9}});
    let user = json!({"type": "user", "subtype": "compact_boundary",
        "compactMetadata": {"postTokens": 9}});
    for passed in [other, user] {
        assert_eq!(
            context_of(&[reply.clone(), passed.clone()]),
            Some(sized(5, SONNET)),
            "{passed}"
        );
    }
}

#[test]
fn neg_a_usage_far_behind_the_end_is_not_used() {
    let mut far = line(&a(SONNET, &input(5)));
    far.extend(filler(1024 * 1024));
    assert_eq!(facts_and_reads(&far).0.context, None);

    let mut huge = line(&a(SONNET, &input(5)));
    huge.extend(filler_line(3 * 1024 * 1024));
    let facts = facts_and_reads(&huge).0;
    assert_eq!((facts.context, facts.last_turn), (None, None));
    assert_eq!(facts.model.as_deref(), Some(SONNET));
}

#[test]
fn neg_a_model_that_is_no_model_id_is_dropped_and_the_tokens_stay() {
    let unnamed = json!({"type": "assistant", "message": {"usage": {"input_tokens": 8}}});
    let tokens = Some(ContextSize {
        tokens: 8,
        model: None,
    });
    for last in [a("gpt-x y", &input(8)), unnamed] {
        assert_eq!(context_of(std::slice::from_ref(&last)), tokens, "{last}");
    }
}

#[test]
fn pos_the_last_turn_is_the_last_speaker_and_its_time() {
    let facts = facts_of(&[
        user("/work/demo", "2025-12-15T12:00:00Z"),
        a(SONNET, &input(1)),
        ai_title("after"),
    ]);
    assert_eq!(
        facts.last_turn,
        Some(LastTurn {
            by: Speaker::Assistant,
            at: T0 + 5_000
        })
    );
    let asked = facts_of(&[a(SONNET, &input(1)), user("/w", "2025-12-15T12:00:09Z")]);
    assert_eq!(
        asked.last_turn,
        Some(LastTurn {
            by: Speaker::User,
            at: T9
        })
    );
}

#[test]
fn neg_no_turn_without_a_readable_time_or_a_conversation() {
    assert_eq!(facts_of(&[ai_title("x")]).last_turn, None);
    // The last speaker has no time to read: an earlier one is not who spoke last.
    let earlier = user("/w", "2025-12-15T12:00:00Z");
    for last in [
        json!({"type": "assistant"}),
        json!({"type": "user", "timestamp": "soon"}),
        json!({"type": "user", "timestamp": 5}),
    ] {
        let facts = facts_of(&[earlier.clone(), last.clone()]);
        assert_eq!(facts.last_turn, None, "{last}");
    }
}

#[test]
fn pos_after_a_compaction_a_reply_without_message_leaves_the_transcripts_model() {
    let bare = json!({"type": "assistant"});
    let lines = [a(SONNET, &input(9)), bare, boundary(&json!(500))];
    assert_eq!(context_of(&lines), Some(sized(500, SONNET)));
}

#[test]
fn neg_a_reply_without_message_leaves_no_older_size_or_turn() {
    let bare = json!({"type": "assistant", "timestamp": "2025-12-15T12:00:09Z"});
    let facts = facts_of(&[a(HAIKU, &input(10)), bare]);
    assert_eq!(facts.context, None, "an older size");
    let newer = LastTurn {
        by: Speaker::Assistant,
        at: T9,
    };
    assert_eq!(facts.last_turn, Some(newer));
}
