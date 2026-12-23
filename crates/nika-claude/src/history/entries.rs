//! One transcript line as history entries (`entriesOf` of 0.x `history.js`).
//!
//! Of a line only `type`, `timestamp` and the blocks of `message.content` are read.

use std::{fmt, io};

use nika_kernel::ids::{ImageRef, ToolUseId};
use nika_kernel::text::{clean, clean_block};
use nika_kernel::view::{EntryImage, EntryKind, HistoryEntry, ImageType, Speaker};
use serde_json::{Map, Value};

use crate::dates::iso_ms;
use crate::picture::{base64_size, declared};
use crate::transcript::lines::object;

/// The most bytes of the text of one entry.
const ENTRY_MAX: usize = 32_768;
/// The most pictures listed for one tool result.
const IMAGES_MAX: usize = 8;
/// The parts of a tool result looked at for pictures.
const PART_MAX: usize = 1000;
/// The most characters of a tool's name.
const TOOL_MAX: usize = 200;
/// The tools that start a subagent.
const LINKED_TOOLS: [&str; 2] = ["Agent", "Task"];

/// The most entries built of one line, the last ones.
const LINE_ENTRIES_MAX: usize = 500;
/// What a subagent id adds to the encoded entry of a call: `"<64 characters>"` for `null`.
const LINK_ROOM: usize = 62;

/// An entry and what links it to a subagent.
#[derive(Clone)]
pub struct RawEntry {
    entry: HistoryEntry,
    tool_use: Option<ToolUseId>,
}

impl RawEntry {
    /// The entry as it is shown.
    #[must_use]
    pub fn entry(&self) -> &HistoryEntry {
        &self.entry
    }

    /// The id of a call that starts a subagent. It never goes to a client.
    #[must_use]
    pub fn tool_use(&self) -> Option<&ToolUseId> {
        self.tool_use.as_ref()
    }

    /// The bytes it takes in a page, its comma and a link it may get included.
    fn encoded_size(&self) -> usize {
        let mut count = Count(0);
        // A counter refuses no byte and an entry has no value that cannot be encoded.
        if serde_json::to_writer(&mut count, &self.entry).is_err() {
            return usize::MAX;
        }
        let link = if self.tool_use.is_some() {
            LINK_ROOM
        } else {
            0
        };
        count.0 + 1 + link
    }
}

/// Counts the bytes written to it.
struct Count(usize);

impl io::Write for Count {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Why entries of a line were left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Full {
    /// There were more than [`LINE_ENTRIES_MAX`].
    Count,
    /// They did not fit the bytes given.
    Bytes,
}

/// The last entries of one line.
#[derive(Debug, Default)]
pub(crate) struct Tail {
    /// Oldest first.
    pub(crate) entries: Vec<RawEntry>,
    /// The bytes they take in a page.
    pub(crate) bytes: usize,
    /// An earlier block shows something and was left out.
    pub(crate) full: Option<Full>,
}

// By hand, so that the tool-use id reaches no log.
impl fmt::Debug for RawEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RawEntry")
            .field("entry", &self.entry)
            .finish_non_exhaustive()
    }
}

/// What one content block shows.
struct Part<'a> {
    kind: EntryKind,
    text: String,
    tool: Option<String>,
    tool_use: Option<ToolUseId>,
    media: Option<ImageType>,
    size: Option<u64>,
    /// The parts of a tool result.
    parts: &'a [Value],
}

impl Part<'_> {
    fn new(kind: EntryKind, text: String) -> Self {
        Self {
            kind,
            text,
            tool: None,
            tool_use: None,
            media: None,
            size: None,
            parts: &[],
        }
    }
}

/// What every entry of one line shares.
#[derive(Clone, Copy)]
struct Line {
    offset: u64,
    at: Option<u64>,
    role: Speaker,
}

/// The entries of the line that starts at `offset`, one per block that shows something: the last
/// ones, at most [`LINE_ENTRIES_MAX`] and as many as fit `room` bytes. A line that is no message
/// of the user or of Claude gives none.
pub(crate) fn entries_of_line(offset: u64, line: &[u8], room: usize) -> Tail {
    let Some(line) = object(line) else {
        return Tail::default();
    };
    let role = match line.get("type").and_then(Value::as_str) {
        Some("user") => Speaker::User,
        Some("assistant") => Speaker::Assistant,
        _ => return Tail::default(),
    };
    let at = line
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(iso_ms);
    let of = Line { offset, at, role };
    match line
        .get("message")
        .and_then(|message| message.get("content"))
    {
        Some(Value::String(text)) => {
            let part = Part::new(EntryKind::Text, text.clone());
            last_of(of.entry(0, part).into_iter(), room)
        }
        // From the last block back, so that the blocks left out are never built.
        Some(Value::Array(blocks)) => {
            let newest_first = blocks.iter().enumerate().rev();
            let built = newest_first.filter_map(|(at, block)| of.entry(at, part(block)?));
            last_of(built, room)
        }
        _ => Tail::default(),
    }
}

/// The entries of `newest_first` that a line may keep.
fn last_of(newest_first: impl Iterator<Item = RawEntry>, room: usize) -> Tail {
    let mut tail = Tail::default();
    for entry in newest_first {
        if tail.entries.len() == LINE_ENTRIES_MAX {
            tail.full = Some(Full::Count);
            break;
        }
        let bytes = tail.bytes.saturating_add(entry.encoded_size());
        if bytes > room {
            tail.full = Some(Full::Bytes);
            break;
        }
        tail.bytes = bytes;
        tail.entries.push(entry);
    }
    tail.entries.reverse();
    tail
}

impl Line {
    /// The entry of block `block`, or `None` when it shows nothing. An empty tool result or a
    /// picture still happened.
    fn entry(self, block: usize, part: Part<'_>) -> Option<RawEntry> {
        let (text, truncated) = fitted(&part.text);
        let stays = matches!(part.kind, EntryKind::ToolResult | EntryKind::Image);
        if text.is_empty() && !stays {
            return None;
        }
        let id = format!("{}:{block}", self.offset);
        let (images, images_more) = images_of(&id, part.parts);
        Some(RawEntry {
            entry: HistoryEntry {
                id,
                at: self.at,
                role: self.role,
                kind: part.kind,
                text,
                tool: part.tool,
                media: part.media,
                size: part.size,
                truncated,
                images,
                images_more,
                subagent: None,
            },
            tool_use: part.tool_use,
        })
    }
}

/// `raw` cut to [`ENTRY_MAX`] bytes at a character and cleaned, and whether it was cut.
fn fitted(raw: &str) -> (String, bool) {
    let end = raw.floor_char_boundary(ENTRY_MAX);
    let cut = raw.get(..end).unwrap_or_default();
    let text = clean_block(cut, ENTRY_MAX).unwrap_or_default();
    (text, end < raw.len())
}

/// What `block` shows; `None` for a block of another kind.
fn part(block: &Value) -> Option<Part<'_>> {
    let block = block.as_object()?;
    let string = |key| block.get(key).and_then(Value::as_str);
    match string("type")? {
        "text" => Some(Part::new(EntryKind::Text, string("text")?.to_owned())),
        "thinking" => Some(Part::new(
            EntryKind::Thinking,
            string("thinking")?.to_owned(),
        )),
        "tool_use" => Some(call(block)),
        "image" => {
            let (media, size) = picture(block);
            Some(Part {
                media,
                size,
                ..Part::new(EntryKind::Image, String::new())
            })
        }
        "tool_result" => Some(result(block.get("content"))),
        _ => None,
    }
}

/// A tool call. Its input is shown as JSON with sorted keys, not in the order Claude wrote them.
fn call(block: &Map<String, Value>) -> Part<'_> {
    let input = block
        .get("input")
        .map_or_else(String::new, Value::to_string);
    let name = block.get("name").and_then(Value::as_str);
    let id = block.get("id").and_then(Value::as_str);
    let linked = name.is_some_and(|name| LINKED_TOOLS.contains(&name));
    Part {
        tool: name.and_then(|name| clean(name, TOOL_MAX)),
        tool_use: id
            .filter(|_| linked)
            .and_then(|id| ToolUseId::parse(id).ok()),
        ..Part::new(EntryKind::ToolUse, input)
    }
}

/// A tool result: its text, or the texts of its parts, and its parts.
fn result(content: Option<&Value>) -> Part<'_> {
    let parts = content
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let text = if let Some(Value::String(text)) = content {
        text.clone()
    } else {
        let texts: Vec<&str> = parts
            .iter()
            .filter(|part| is_of(part, "text"))
            .filter_map(|part| part.get("text")?.as_str())
            .collect();
        texts.join("\n")
    };
    Part {
        parts,
        ..Part::new(EntryKind::ToolResult, text)
    }
}

fn is_of(part: &Value, kind: &str) -> bool {
    part.get("type").and_then(Value::as_str) == Some(kind)
}

/// The type and size of an `image` block with a base64 source of an accepted type, else neither.
fn picture(block: &Map<String, Value>) -> (Option<ImageType>, Option<u64>) {
    let Some(source) = block.get("source") else {
        return (None, None);
    };
    let string = |key| source.get(key).and_then(Value::as_str);
    let media = string("media_type")
        .filter(|_| string("type") == Some("base64"))
        .and_then(declared);
    let size = media.and_then(|_| base64_size(string("data")?));
    (media, size)
}

/// The pictures among the first [`PART_MAX`] `parts` of the block `id`, at most [`IMAGES_MAX`] of
/// them, and how many more there are.
fn images_of(id: &str, parts: &[Value]) -> (Vec<EntryImage>, u32) {
    let pictures: Vec<(usize, &Map<String, Value>)> = parts
        .iter()
        .take(PART_MAX)
        .enumerate()
        .filter(|(_, part)| is_of(part, "image"))
        .filter_map(|(at, part)| Some((at, part.as_object()?)))
        .collect();
    let listed: Vec<EntryImage> = pictures
        .iter()
        .take(IMAGES_MAX)
        .filter_map(|&(at, part)| {
            let (media, size) = picture(part);
            let r#ref = ImageRef::parse(&format!("{id}.{at}")).ok()?;
            Some(EntryImage { r#ref, media, size })
        })
        .collect();
    let more = pictures.len() - listed.len();
    (listed, u32::try_from(more).unwrap_or(u32::MAX))
}
