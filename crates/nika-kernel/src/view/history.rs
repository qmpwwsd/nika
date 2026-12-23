//! The wire shapes of a transcript's history, a page at a time.

use serde::{Deserialize, Serialize};

use super::Speaker;
use crate::ids::{ImageRef, SubagentId};

/// The entries of a page that asks for no number.
pub const LIMIT_DEFAULT: u16 = 50;
/// The most entries a page can ask for.
pub const LIMIT_MAX: u16 = 200;
/// The most encoded bytes of one page, so that its answer fits one frame.
pub const PAGE_MAX: usize = 900_000;

/// Which page of a transcript is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRequest {
    /// The page ends before this byte offset; `None` for the newest page.
    pub before: Option<u64>,
    /// How many entries the page should hold.
    pub limit: u16,
}

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// Words of the user or of Claude.
    Text,
    /// Claude's thinking.
    Thinking,
    /// A call of a tool; its text is the input as JSON.
    ToolUse,
    /// What a tool answered.
    ToolResult,
    /// A picture in a message.
    Image,
}

/// The kind of a picture nika may show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageType {
    /// `image/png`.
    Png,
    /// `image/jpeg`.
    Jpeg,
    /// `image/gif`.
    Gif,
    /// `image/webp`.
    Webp,
}

/// A picture of a tool result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryImage {
    /// Where it is in the transcript.
    pub r#ref: ImageRef,
    /// Its declared type, when it is one of [`ImageType`].
    pub media: Option<ImageType>,
    /// Its decoded size in bytes, estimated from the length of its data.
    pub size: Option<u64>,
}

/// One content block of a transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// `<offset of the line>:<content block>`, the same on every page.
    pub id: String,
    /// When the line was written, Unix milliseconds.
    pub at: Option<u64>,
    /// Whose line it is.
    pub role: Speaker,
    /// What it is.
    pub kind: EntryKind,
    /// Its text, cleaned for display.
    pub text: String,
    /// The tool that was called.
    pub tool: Option<String>,
    /// The type of a picture.
    pub media: Option<ImageType>,
    /// The size of a picture in bytes.
    pub size: Option<u64>,
    /// The text was cut.
    pub truncated: bool,
    /// The pictures of a tool result.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<EntryImage>,
    /// The pictures of it left out.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub images_more: u32,
    /// The subagent a call started.
    pub subagent: Option<SubagentId>,
}

/// One page of a transcript, oldest entry first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPage {
    /// Its entries.
    pub entries: Vec<HistoryEntry>,
    /// What to ask for the page before this one; `None` at the start of the transcript.
    pub next_before: Option<u64>,
    /// Entries of the page were left out.
    pub cut: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_kinds_and_types_are_their_words_on_the_wire() {
        for (kind, word) in [
            (EntryKind::Text, "\"text\""),
            (EntryKind::Thinking, "\"thinking\""),
            (EntryKind::ToolUse, "\"tool_use\""),
            (EntryKind::ToolResult, "\"tool_result\""),
            (EntryKind::Image, "\"image\""),
        ] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), word);
            assert_eq!(serde_json::from_str::<EntryKind>(word).unwrap(), kind);
        }
        for (kind, word) in [
            (ImageType::Png, "\"png\""),
            (ImageType::Jpeg, "\"jpeg\""),
            (ImageType::Gif, "\"gif\""),
            (ImageType::Webp, "\"webp\""),
        ] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), word);
            assert_eq!(serde_json::from_str::<ImageType>(word).unwrap(), kind);
        }
    }

    #[test]
    fn neg_other_words_are_no_kind_and_no_type() {
        assert!(serde_json::from_str::<EntryKind>("\"toolUse\"").is_err());
        assert!(serde_json::from_str::<ImageType>("\"svg\"").is_err());
    }

    #[test]
    fn pos_a_page_survives_the_wire() {
        let page = HistoryPage {
            entries: Vec::new(),
            next_before: None,
            cut: true,
        };
        let text = serde_json::to_string(&page).unwrap();
        assert_eq!(text, r#"{"entries":[],"next_before":null,"cut":true}"#);
        assert_eq!(serde_json::from_str::<HistoryPage>(&text).unwrap(), page);
    }
}
