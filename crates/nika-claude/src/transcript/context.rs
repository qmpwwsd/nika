//! The context size and the last turn, read from the end of a transcript.
//!
//! Of an entry only these keys are read (rule 4): `type` and `timestamp`; of a reply
//! `message.model` and the three input counts of `message.usage`; of a `compact_boundary`
//! `subtype` and `compactMetadata.postTokens`.

use nika_kernel::ids::ModelId;
use nika_kernel::view::Speaker;
use serde_json::{Map, Value};

use crate::dates::iso_ms;

/// The most tokens a context can hold: more is no count.
pub(super) const TOKENS_MAX: u64 = 10_000_000;

/// The counts of `message.usage` that make up the context. Output tokens are not part of it.
const COUNTS: [&str; 3] = [
    "input_tokens",
    "cache_read_input_tokens",
    "cache_creation_input_tokens",
];

/// How full the context of a session is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextSize {
    /// The tokens in it, at most ten million.
    pub tokens: u64,
    /// The model that counted them, when its name is a model id.
    pub model: Option<ModelId>,
}

/// Who spoke last, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastTurn {
    /// Who.
    pub by: Speaker,
    /// When, Unix milliseconds.
    pub at: u64,
}

/// The size the last reply or compaction of `lines` gives. An older one is an older size, so a
/// last one that cannot be read gives none. `model` is the transcript's own model, for a
/// compaction whose reply is not in `lines`.
pub(super) fn context_size(
    lines: &[Map<String, Value>],
    model: Option<&str>,
) -> Option<ContextSize> {
    for (at, line) in lines.iter().enumerate().rev() {
        if is_boundary(line) {
            return after_compaction(line, &lines[..at], model);
        }
        if let Some(message) = reply(line) {
            return of_reply(message);
        }
    }
    None
}

/// The last `user` or `assistant` entry of `lines`; none when its time cannot be read.
pub(super) fn last_turn(lines: &[Map<String, Value>]) -> Option<LastTurn> {
    let (by, line) = lines.iter().rev().find_map(|line| {
        let by = match line.get("type")?.as_str()? {
            "user" => Speaker::User,
            "assistant" => Speaker::Assistant,
            _ => return None,
        };
        Some((by, line))
    })?;
    let at = iso_ms(line.get("timestamp")?.as_str()?)?;
    Some(LastTurn { by, at })
}

fn is_boundary(line: &Map<String, Value>) -> bool {
    let is = |key, value| line.get(key).and_then(Value::as_str) == Some(value);
    is("type", "system") && is("subtype", "compact_boundary")
}

/// The `message` of a reply of the model. One whose model starts with `<` is none: Claude writes
/// it itself, with a usage of zeros. A reply without a `message` is one with a null one: its size
/// is not known, and an older reply's size must not stand for it.
fn reply(line: &Map<String, Value>) -> Option<&Value> {
    if line.get("type")?.as_str()? != "assistant" {
        return None;
    }
    let message = line.get("message").unwrap_or(&Value::Null);
    let synthetic = model_name(message).is_some_and(|model| model.starts_with('<'));
    (!synthetic).then_some(message)
}

fn model_name(message: &Value) -> Option<&str> {
    message.get("model")?.as_str()
}

fn model_id(name: Option<&str>) -> Option<ModelId> {
    ModelId::parse(name?).ok()
}

/// The sum of [`COUNTS`], an absent or null one counting as 0.
fn of_reply(message: &Value) -> Option<ContextSize> {
    let usage = message.get("usage")?.as_object()?;
    let mut tokens = 0;
    for key in COUNTS {
        let count = match usage.get(key) {
            None | Some(Value::Null) => 0,
            Some(value) => count(value)?,
        };
        tokens += count;
    }
    (tokens <= TOKENS_MAX).then(|| ContextSize {
        tokens,
        model: model_id(model_name(message)),
    })
}

/// A whole number from 0 to [`TOKENS_MAX`].
fn count(value: &Value) -> Option<u64> {
    value.as_u64().filter(|count| *count <= TOKENS_MAX)
}

/// The size a `compact_boundary` leaves, with the model of the last reply `before` it.
fn after_compaction(
    boundary: &Map<String, Value>,
    before: &[Map<String, Value>],
    model: Option<&str>,
) -> Option<ContextSize> {
    let tokens = count(boundary.get("compactMetadata")?.get("postTokens")?)?;
    let replied = before.iter().rev().find_map(reply);
    Some(ContextSize {
        tokens,
        model: model_id(replied.and_then(model_name)).or_else(|| model_id(model)),
    })
}
