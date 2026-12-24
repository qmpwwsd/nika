//! The subagents of a session: `<transcript folder>/<session>/subagents`, which holds
//! `agent-<id>.meta.json` and `agent-<id>.jsonl`.
//!
//! Every name comes from nika's own listing, never from a request, and no link is followed
//! (rule 9). Of a meta only the keys of [`Subagent`] are kept (rule 4), and nothing is cached:
//! `finished` can go away again.
//!
//! Over 400 lines: the module and all its cases, which share their fixtures.

use std::collections::BTreeSet;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use nika_kernel::ids::{SubagentId, ToolUseId};
use nika_kernel::text::clean;
use nika_platform::safe_read::{is_real_dir, read_bounded};
use nika_platform::user::Owner;
use serde_json::{Map, Value};

use crate::transcript::{TranscriptFile, hidden};

/// The most metas, transcripts or `.session` files read of one folder: the first by name.
pub(crate) const LIST_MAX: usize = 1024;
/// The most bytes of a meta file.
const META_MAX: u64 = 64 * 1024;
/// The most bytes of one text of a meta.
const TEXT_MAX: usize = 4096;
/// The most characters of a label.
const LABEL_MAX: usize = 24;
/// The characters of a subagent type that are looked at for its label, as 0.x.
const TYPE_MAX: usize = 80;

/// What the meta file of a subagent says. The texts are as Claude wrote them, not cleaned for
/// display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subagent {
    /// From the file's name.
    pub id: SubagentId,
    /// The type of the subagent.
    pub agent_type: Option<String>,
    /// What it was asked to do, in a few words.
    pub description: Option<String>,
    /// Its model: `model`, else `pickedEffortModel`.
    pub model: Option<String>,
    /// The tool call of the parent that started it.
    pub tool_use: Option<ToolUseId>,
    /// Its loop stopped. It can start again.
    pub finished: bool,
    /// When its transcript was last written, Unix milliseconds.
    pub last_activity: Option<u64>,
}

/// The transcript of a subagent as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentFile {
    /// From the file's name.
    pub id: SubagentId,
    /// The file.
    pub path: PathBuf,
    /// When it was last written, Unix milliseconds.
    pub mtime_ms: u64,
    /// Its size in bytes.
    pub size: u64,
}

/// The subagents of the session of `file` that have a meta `owner` owns, by id. Read again on
/// every call.
#[must_use]
pub fn read_subagents(file: &TranscriptFile, owner: &Owner) -> Vec<Subagent> {
    let Some(folder) = folder(file) else {
        return Vec::new();
    };
    let mut found: Vec<Subagent> = first_names(&folder, LIST_MAX, |name| {
        id_of(name, ".meta.json").is_some()
    })
    .iter()
    .filter_map(|name| read_meta(&folder, id_of(name, ".meta.json")?, owner))
    .collect();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// The transcripts in the `subagents` folder of the session of `file`, by id: regular files,
/// listed and not opened.
#[must_use]
pub fn transcripts(file: &TranscriptFile) -> Vec<SubagentFile> {
    listed_transcripts(file).0
}

/// As [`transcripts`], and whether the listing is whole: `false` when the folder is there and
/// cannot be listed, or a file in it cannot be looked at.
#[must_use]
pub fn listed_transcripts(file: &TranscriptFile) -> (Vec<SubagentFile>, bool) {
    let Some(folder) = folder(file) else {
        let parent = file.path.parent();
        let at = parent.map(|dir| dir.join(file.session.as_str()).join("subagents"));
        return (Vec::new(), !at.is_some_and(|at| hidden(&at)));
    };
    let mut whole = fs::read_dir(&folder).is_ok();
    let mut found: Vec<SubagentFile> =
        first_names(&folder, LIST_MAX, |name| id_of(name, ".jsonl").is_some())
            .iter()
            .filter_map(|name| {
                let path = folder.join(name);
                whole &= !hidden(&path);
                let meta = regular(&path)?;
                Some(SubagentFile {
                    id: id_of(name, ".jsonl")?,
                    mtime_ms: mtime_ms(&meta),
                    size: meta.len(),
                    path,
                })
            })
            .collect();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    (found, whole)
}

/// The label of a subagent of `agent_type`: a built-in type's kind, else its own name.
#[must_use]
pub fn label(agent_type: Option<&str>) -> String {
    match agent_type {
        Some("Explore" | "claude-code-guide" | "web-fetch") => "scout".to_owned(),
        Some("Plan") => "designer".to_owned(),
        Some("statusline-setup") => "coder".to_owned(),
        Some("general-purpose" | "claude" | "fork") | None => "agent".to_owned(),
        Some(other) => own_name(other),
    }
}

/// The cleaned name after its last `:` (a plugin's `plugin:name` shows `name`), at most
/// [`LABEL_MAX`] characters.
fn own_name(agent_type: &str) -> String {
    let Some(name) = clean(agent_type, TYPE_MAX) else {
        return "agent".to_owned();
    };
    let last = name
        .rsplit(':')
        .next()
        .map(str::trim)
        .filter(|last| !last.is_empty())
        .unwrap_or(&name);
    if last.chars().count() <= LABEL_MAX {
        return last.to_owned();
    }
    let mut cut: String = last.chars().take(LABEL_MAX - 1).collect();
    cut.push('…');
    cut
}

/// `<transcript folder>/<session>/subagents`, when both parts below the transcript folder are
/// real folders.
fn folder(file: &TranscriptFile) -> Option<PathBuf> {
    let session = file.path.parent()?.join(file.session.as_str());
    let subagents = session.join("subagents");
    (is_real_dir(&session) && is_real_dir(&subagents)).then_some(subagents)
}

/// The first `limit` names in `folder`, by name, that `wanted` takes. No more than that is kept,
/// however large the folder is.
pub(crate) fn first_names(
    folder: &Path,
    limit: usize,
    wanted: impl Fn(&str) -> bool,
) -> Vec<String> {
    let Ok(listing) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names = BTreeSet::new();
    for item in listing.filter_map(Result::ok) {
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        if wanted(&name) {
            names.insert(name);
            if names.len() > limit {
                names.pop_last();
            }
        }
    }
    names.into_iter().collect()
}

/// The id in `agent-<id><suffix>`.
fn id_of(name: &str, suffix: &str) -> Option<SubagentId> {
    SubagentId::parse(name.strip_prefix("agent-")?.strip_suffix(suffix)?).ok()
}

/// The subagent `id` of `folder`; `None` when its meta is unsafe, too large or no object.
fn read_meta(folder: &Path, id: SubagentId, owner: &Owner) -> Option<Subagent> {
    let path = folder.join(format!("agent-{id}.meta.json"));
    let bytes = read_bounded(&path, META_MAX, owner).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let meta = value.as_object()?;
    let transcript = regular(&folder.join(format!("agent-{id}.jsonl")));
    Some(Subagent {
        agent_type: short(meta, "agentType"),
        description: text(meta, "description").map(cut),
        model: short(meta, "model").or_else(|| short(meta, "pickedEffortModel")),
        tool_use: text(meta, "toolUseId").and_then(|id| ToolUseId::parse(id).ok()),
        finished: meta.get("finished").and_then(Value::as_bool) == Some(true),
        last_activity: transcript.as_ref().map(mtime_ms),
        id,
    })
}

/// The non-empty string of `key`.
fn text<'a>(meta: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    meta.get(key)?.as_str().filter(|text| !text.is_empty())
}

/// The string of `key` that is kept whole or not at all: `None` over [`TEXT_MAX`] bytes.
fn short(meta: &Map<String, Value>, key: &str) -> Option<String> {
    text(meta, key)
        .filter(|text| text.len() <= TEXT_MAX)
        .map(str::to_owned)
}

/// At most [`TEXT_MAX`] bytes of `text`, cut between two characters.
fn cut(text: &str) -> String {
    text[..text.floor_char_boundary(TEXT_MAX)].to_owned()
}

/// The facts of the file at `path`, when it is a regular file and no link.
fn regular(path: &Path) -> Option<Metadata> {
    fs::symlink_metadata(path).ok().filter(Metadata::is_file)
}

/// When the file of `meta` was last written, Unix milliseconds; 0 when the OS does not say.
pub(crate) fn mtime_ms(meta: &Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .and_then(|since| u64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::fs;
    use std::fs::File;
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    use nika_kernel::ids::SessionId;
    use nika_platform::user::{Owner, current_owner};
    use serde_json::{Value, json};

    use super::{LIST_MAX, Subagent, label, read_subagents, transcripts};
    use crate::testing::{ClaudeFixture, S1};
    use crate::transcript::TranscriptFile;

    const MS: u64 = 1_765_800_000_000;

    fn me() -> Owner {
        current_owner().unwrap()
    }

    /// A transcript of S1 with nothing next to it yet.
    fn session(f: &ClaudeFixture) -> TranscriptFile {
        TranscriptFile {
            session: SessionId::parse(S1).unwrap(),
            path: f.transcript("demo", S1, &[]),
            mtime_ms: 0,
            size: 0,
        }
    }

    fn rel(name: &str) -> String {
        format!("projects/demo/{S1}/subagents/{name}")
    }

    fn meta(f: &ClaudeFixture, id: &str, value: &Value) -> PathBuf {
        f.raw(
            &rel(&format!("agent-{id}.meta.json")),
            value.to_string().as_bytes(),
        )
    }

    fn jsonl(f: &ClaudeFixture, id: &str) -> PathBuf {
        f.raw(&rel(&format!("agent-{id}.jsonl")), b"{}\n")
    }

    fn written_at(path: &PathBuf, ms: u64) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_millis(ms))
            .unwrap();
    }

    fn read(file: &TranscriptFile) -> Vec<Subagent> {
        read_subagents(file, &me())
    }

    fn ids(subagents: &[Subagent]) -> Vec<&str> {
        subagents.iter().map(|one| one.id.as_str()).collect()
    }

    fn file_ids(file: &TranscriptFile) -> Vec<String> {
        transcripts(file)
            .into_iter()
            .map(|one| one.id.to_string())
            .collect()
    }

    #[test]
    fn pos_metas_are_read_with_the_activity_of_their_transcript() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        meta(
            &f,
            "a2",
            &json!({"agentType": "Plan", "pickedEffortModel": "claude-haiku-5-5"}),
        );
        meta(
            &f,
            "a1",
            &json!({"agentType": "Explore", "description": "List files", "model": "sonnet",
                    "pickedEffortModel": "claude-haiku-5-5", "toolUseId": "toolu_1",
                    "finished": true}),
        );
        written_at(&jsonl(&f, "a1"), MS);
        written_at(&jsonl(&f, "a2"), MS + 5);

        let found = read(&file);

        assert_eq!(ids(&found), ["a1", "a2"]);
        let (a1, a2) = (&found[0], &found[1]);
        assert_eq!(a1.agent_type.as_deref(), Some("Explore"));
        assert_eq!(a1.description.as_deref(), Some("List files"));
        assert_eq!(a1.model.as_deref(), Some("sonnet"));
        assert_eq!(a1.tool_use.as_ref().unwrap().as_str(), "toolu_1");
        assert!(a1.finished);
        assert_eq!(a1.last_activity, Some(MS));
        assert_eq!(a2.model.as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(a2.tool_use, None);
        assert!(!a2.finished);
        assert_eq!(a2.last_activity, Some(MS + 5));
    }

    #[test]
    fn pos_metas_are_in_the_order_of_their_ids() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        // By file name `agent-a-1.` comes before `agent-a.`; by id it does not.
        meta(&f, "a-1", &json!({}));
        meta(&f, "a", &json!({}));
        jsonl(&f, "a-1");
        jsonl(&f, "a");
        assert_eq!(ids(&read(&file)), ["a", "a-1"]);
        assert_eq!(file_ids(&file), ["a", "a-1"]);
    }

    #[test]
    fn neg_a_broken_or_linked_meta_and_a_linked_folder_list_nothing() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        f.raw(&rel("agent-broken.meta.json"), b"{");
        f.raw(&rel("agent-array.meta.json"), b"[]");
        let big = json!({"description": "x".repeat(64 * 1024)});
        meta(&f, "big", &big);
        meta(&f, "good", &json!({}));
        assert_eq!(ids(&read(&file)), ["good"]);

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let folder = file.path.parent().unwrap().join(S1);
            let subagents = folder.join("subagents");
            let outside = f.raw("outside/real.json", b"{}");
            symlink(&outside, subagents.join("agent-linked.meta.json")).unwrap();
            symlink(&outside, subagents.join("agent-good.jsonl")).unwrap();
            let found = read(&file);
            assert_eq!(ids(&found), ["good"]);
            assert_eq!(found[0].last_activity, None);
            assert_eq!(file_ids(&file), [""; 0]);

            jsonl(&f, "kept");
            assert_eq!(file_ids(&file), ["kept"]);
            // A linked `subagents` folder, then a linked session folder.
            let moved = f.raw("elsewhere/marker", b"");
            let elsewhere = moved.parent().unwrap();
            fs::rename(&subagents, elsewhere.join("subagents")).unwrap();
            symlink(elsewhere.join("subagents"), &subagents).unwrap();
            assert_eq!(read(&file), []);
            assert_eq!(file_ids(&file), [""; 0]);

            fs::remove_file(&subagents).unwrap();
            fs::remove_dir(&folder).unwrap();
            symlink(elsewhere, &folder).unwrap();
            assert_eq!(read(&file), []);
            assert_eq!(file_ids(&file), [""; 0]);
        }
    }

    #[test]
    fn neg_a_tool_use_id_of_another_shape_is_none() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        let bad = [json!(7), json!(""), json!("a b"), json!("a".repeat(129))];
        for (at, value) in bad.iter().enumerate() {
            meta(&f, &format!("bad{at}"), &json!({"toolUseId": value}));
        }
        meta(&f, "kept", &json!({"toolUseId": "a".repeat(128)}));

        let found = read(&file);

        assert_eq!(found.len(), 5);
        for one in &found[..4] {
            assert_eq!(one.tool_use, None, "{}", one.id);
        }
        assert_eq!(
            found[4].tool_use.as_ref().unwrap().as_str(),
            "a".repeat(128)
        );
    }

    #[test]
    fn neg_a_meta_text_over_4096_bytes_is_no_value_and_a_description_is_cut() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        let long = "a".repeat(4097);
        // Byte 4096 sits inside the last `é`.
        let description = format!("x{}", "é".repeat(2048));
        meta(
            &f,
            "a1",
            &json!({"agentType": long, "model": long, "pickedEffortModel": "opus",
                    "toolUseId": long, "description": description}),
        );
        let edge = "b".repeat(4096);
        meta(
            &f,
            "a2",
            &json!({"agentType": edge, "model": edge, "description": edge}),
        );
        meta(
            &f,
            "a3",
            &json!({"agentType": 7, "model": "", "finished": "yes"}),
        );

        let found = read(&file);

        assert_eq!(found[0].agent_type, None);
        assert_eq!(found[0].model.as_deref(), Some("opus"));
        assert_eq!(found[0].tool_use, None);
        let cut = format!("x{}", "é".repeat(2047));
        assert_eq!(found[0].description.as_deref(), Some(cut.as_str()));
        assert_eq!(found[1].agent_type.as_deref(), Some(edge.as_str()));
        assert_eq!(found[1].model.as_deref(), Some(edge.as_str()));
        assert_eq!(found[1].description.as_deref(), Some(edge.as_str()));
        assert_eq!(found[2].agent_type, None);
        assert_eq!(found[2].model, None);
        assert!(!found[2].finished);
    }

    #[test]
    fn pos_a_meta_without_a_transcript_is_listed_and_a_transcript_without_a_meta_is_only_a_file() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        meta(&f, "onlymeta", &json!({"finished": true}));
        let path = jsonl(&f, "onlyjsonl");
        written_at(&path, MS);

        let found = read(&file);

        assert_eq!(ids(&found), ["onlymeta"]);
        assert_eq!(found[0].last_activity, None);
        let files = transcripts(&file);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].id.as_str(), "onlyjsonl");
        assert_eq!(files[0].path, path);
        assert_eq!(files[0].mtime_ms, MS);
        assert_eq!(files[0].size, 3);
    }

    #[test]
    fn pos_finished_is_read_again_each_time() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        for (value, finished) in [
            (json!({"finished": true}), true),
            (json!({"finished": false}), false),
            (json!({"finished": true}), true),
            (json!({}), false),
        ] {
            meta(&f, "a1", &value);
            assert_eq!(read(&file)[0].finished, finished, "{value}");
        }
    }

    #[test]
    fn neg_only_exact_transcript_names_are_files() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        assert_eq!(file_ids(&file), [""; 0], "no folder yet");
        let long = format!("agent-{}.jsonl", "x".repeat(65));
        for name in [
            "agent-.jsonl",
            "agent-a1.jsonl.bak",
            "xagent-a1.jsonl",
            "agent-a1.meta.json",
            "Agent-a1.jsonl",
            "agent-a b.jsonl",
            "agent-a.b.jsonl",
            "agent-a1.JSONL",
            long.as_str(),
        ] {
            f.raw(&rel(name), b"{}");
        }
        // A folder with a transcript's name.
        f.raw(&rel("agent-folder.jsonl/inner"), b"");
        assert_eq!(file_ids(&file), [""; 0]);
    }

    #[test]
    fn neg_only_the_first_metas_by_name_are_read() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        for n in 0..=LIST_MAX {
            meta(&f, &format!("{n:04}"), &json!({}));
        }
        let found = read(&file);
        assert_eq!(LIST_MAX, 1024);
        assert_eq!(found.len(), 1024);
        assert_eq!(found[0].id.as_str(), "0000");
        assert_eq!(found[1023].id.as_str(), "1023");
    }

    #[test]
    fn neg_only_the_first_transcripts_by_name_are_files() {
        let f = ClaudeFixture::new();
        let file = session(&f);
        for n in 0..=LIST_MAX {
            jsonl(&f, &format!("{n:04}"));
        }
        let found = file_ids(&file);
        assert_eq!(found.len(), 1024);
        assert_eq!(found[0], "0000");
        assert_eq!(found[1023], "1023");
    }

    #[test]
    fn pos_labels_of_subagent_types() {
        for (agent_type, expected) in [
            (Some("Explore"), "scout"),
            (Some("claude-code-guide"), "scout"),
            (Some("web-fetch"), "scout"),
            (Some("Plan"), "designer"),
            (Some("general-purpose"), "agent"),
            (Some("claude"), "agent"),
            (Some("fork"), "agent"),
            (None, "agent"),
            (Some("statusline-setup"), "coder"),
            (Some("plug:deep-check"), "deep-check"),
            (Some("a:b:last"), "last"),
            (Some("plug:"), "plug:"),
            (Some("explore"), "explore"),
            (Some("plug:Explore"), "Explore"),
            (Some(" \u{1b}[2m "), "agent"),
            (Some("plug:\u{1b}[1mbold\u{1b}[0m"), "bold"),
            (Some("abcdefghijklmnopqrstuvwx"), "abcdefghijklmnopqrstuvwx"),
        ] {
            assert_eq!(label(agent_type), expected, "{agent_type:?}");
        }
        let thirty = "é".repeat(30);
        assert_eq!(label(Some(&thirty)), format!("{}…", "é".repeat(23)));
    }
}
