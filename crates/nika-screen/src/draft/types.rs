//! What the reader of the input box gives back.

use std::fmt;

/// The kind of the input box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxMode {
    /// A prompt to Claude.
    Prompt,
    /// A shell command, behind `!`.
    Bash,
}

/// Why a draft must not be read back or written over: the first that holds, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// The box shows an entry of the history.
    History,
    /// A row shape that reads two ways or not at all.
    Layout,
    /// So many rows that some may be off screen.
    Tall,
    /// A paste or image placeholder stands for text the screen does not show.
    Pasted,
    /// Spaces typed at the end, which the screen cannot tell from padding.
    Trailing,
}

/// What the box holds. The text is the user's own, unchanged: it is a text area's value, so it
/// is not cleaned, and `Debug` does not print it.
#[derive(Clone, PartialEq, Eq)]
pub enum DraftText {
    /// Nothing typed.
    Empty,
    /// The typed text.
    Text(String),
    /// Text nika cannot read whole.
    Unreadable(Unreadable),
}

impl fmt::Debug for DraftText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Empty"),
            Self::Text(_) => f.write_str("Text(..)"),
            Self::Unreadable(why) => f.debug_tuple("Unreadable").field(why).finish(),
        }
    }
}

/// Where the box is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputBox {
    /// The row of the top rule.
    pub top: usize,
    /// The row of the bottom rule.
    pub bottom: usize,
    /// The header row of the task list pinned above the box.
    pub tasks: Option<usize>,
}

/// The input box as the screen shows it. `Debug` prints neither the text nor the suggestion.
#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    /// What is typed.
    pub text: DraftText,
    /// The kind of box.
    pub mode: BoxMode,
    /// 16 hex digits of the text and the mode; `None` when unreadable.
    pub sig: Option<String>,
    /// Where the box is.
    pub place: InputBox,
    /// Whether the cursor is after the last character.
    pub cursor_at_end: bool,
    /// Claude's suggestion in an empty box, cleaned.
    pub suggestion: Option<String>,
    /// Whether the empty box says that messages are queued.
    pub queued: bool,
    /// Whether a readable box also shows text of Claude. Always false for an unreadable draft:
    /// to know whether a box holds such text before pressing Enter, use [`Squashed::ghost`].
    pub ghost: bool,
}

impl fmt::Debug for Draft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draft")
            .field("text", &self.text)
            .field("mode", &self.mode)
            .field("sig", &self.sig)
            .field("place", &self.place)
            .field("cursor_at_end", &self.cursor_at_end)
            .field("suggestion", &self.suggestion.as_ref().map(|_| ".."))
            .field("queued", &self.queued)
            .field("ghost", &self.ghost)
            .finish()
    }
}

/// What a box really holds, to compare with what was put into it. The text is the user's own,
/// so `Debug` does not print it.
#[derive(Clone, PartialEq, Eq)]
pub struct Squashed {
    /// The typed text with every white space removed.
    pub text: String,
    /// Whether any row of the box held text of Claude, also when the draft is unreadable. Use
    /// this one before pressing Enter; [`Draft::ghost`] is false for an unreadable draft.
    pub ghost: bool,
}

impl fmt::Debug for Squashed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Squashed")
            .field("text", &"..")
            .field("ghost", &self.ghost)
            .finish()
    }
}
