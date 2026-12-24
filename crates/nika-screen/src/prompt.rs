//! Claude's permission prompt and the word bypass near it.
//!
//! The port of `promptFromRows`, `promptTopRow`, `bypassWindow` of `src/mode.js` and `promptSig` of
//! `src/session-control.js` of 0.x.

use std::fmt;

use crate::footer::{PROMPT_ROWS, block_end, footer_end, numbered_tail, prompt_parts, tail};
use crate::screen::Screen;
use crate::text::{mentions_bypass, sig16};

/// One option of a permission prompt.
#[derive(Clone, PartialEq, Eq)]
pub struct PromptOption {
    /// The digit that answers it, from 1.
    pub n: u8,
    /// The label, cleaned, at most 80 characters.
    pub label: String,
}

/// Claude's permission prompt.
#[derive(Clone, PartialEq, Eq)]
pub struct Prompt {
    /// The row above option 1, cleaned, at most 200 characters.
    pub question: String,
    /// The options, 1 to 9 without a gap, at least two.
    pub options: Vec<PromptOption>,
    /// The signature of the raw rows of the prompt's window; an answer must name it.
    pub sig: String,
    /// Whether [`bypass_window`] holds for the screen.
    pub bypass: bool,
    /// The screen row of the question, from 0.
    pub top: usize,
}

/// The label is the user's screen: it is counted, never printed.
impl fmt::Debug for PromptOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PromptOption")
            .field("n", &self.n)
            .field("label_chars", &self.label.chars().count())
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Prompt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Prompt")
            .field("question_chars", &self.question.chars().count())
            .field("options", &self.options)
            .field("sig", &self.sig)
            .field("bypass", &self.bypass)
            .field("top", &self.top)
            .finish()
    }
}

/// The permission prompt on `screen`, or `None` when its last rows are not one.
#[must_use]
pub fn permission_prompt(screen: &Screen) -> Option<Prompt> {
    let texts = screen.texts();
    let shown = texts.get(..footer_end(&texts)).unwrap_or(&texts);
    let numbered = numbered_tail(shown, PROMPT_ROWS);
    let window: Vec<String> = numbered.iter().map(|&(_, row)| row.to_owned()).collect();
    let parts = prompt_parts(&window)?;
    let &(top, _) = numbered.get(parts.first.checked_sub(1)?)?;
    let options = parts
        .options
        .into_iter()
        .map(|(n, label)| PromptOption { n, label })
        .collect();
    Some(Prompt {
        question: parts.question,
        options,
        sig: sig16(window.join("\n").as_bytes()),
        bypass: bypass_window(screen),
        top,
    })
}

/// Whether the rows where a prompt sits mention bypass. No cut may shrink what this reads, so it
/// looks at three windows: the one that ends at the footer (below the two dialogs above the input
/// box), the one that ends above a subagent or task list, and the one that ends at the last row.
#[must_use]
pub fn bypass_window(screen: &Screen) -> bool {
    let texts = screen.texts();
    [footer_end(&texts), block_end(&texts), texts.len()]
        .into_iter()
        .any(|end| {
            let shown = texts.get(..end).unwrap_or(&texts);
            mentions_bypass(&tail(shown, PROMPT_ROWS).join(" "))
        })
}

#[cfg(test)]
mod tests;
