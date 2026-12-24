//! The permission mode as Claude's footer shows it, and the vim mark before it.
//!
//! The port of the footer rules of `src/mode.js` of 0.x. They fail closed: a row nika does not
//! know is `Unknown`, and `Manual` comes only from Claude's positive marker.

use crate::footer::last_non_blank;
use crate::screen::Screen;
use crate::text::{js_space, plain};

/// A permission mode of Claude.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `manual mode`: Claude asks before it acts.
    Manual,
    /// `accept edits`.
    AcceptEdits,
    /// `plan mode`.
    Plan,
    /// `auto mode`.
    Auto,
    /// `bypass permissions`.
    BypassPermissions,
    /// `don't ask`.
    DontAsk,
}

/// What the last row of the screen is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Footer {
    /// A mode line.
    Mode(Mode),
    /// `! for shell mode`: a mode line of the `!` box, which names no mode.
    Shell,
    /// Anything else.
    Unknown,
}

/// The vim mode Claude shows before the footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimMark {
    /// `-- INSERT --`.
    Insert,
    /// `-- NORMAL --`.
    Normal,
}

const INSERT: &str = "-- INSERT --";
const NORMAL: &str = "-- NORMAL --";

/// The footer of the screen.
#[must_use]
pub fn footer(screen: &Screen) -> Footer {
    footer_of(&screen.texts())
}

/// The footer of these rows.
pub(crate) fn footer_of(texts: &[String]) -> Footer {
    last_non_blank(texts, 1)
        .first()
        .map_or(Footer::Unknown, |row| mode_line(row))
}

/// The vim mark at the start of the footer row.
#[must_use]
pub fn vim_mark(screen: &Screen) -> Option<VimMark> {
    let row = plain(&last_non_blank(&screen.texts(), 1).pop()?);
    let rest = after_indent(&row)?;
    if rest.starts_with(INSERT) {
        Some(VimMark::Insert)
    } else if rest.starts_with(NORMAL) {
        Some(VimMark::Normal)
    } else {
        None
    }
}

/// One row read as a footer.
pub(crate) fn mode_line(row: &str) -> Footer {
    let Some(rest) = after_indent(row) else {
        return Footer::Unknown;
    };
    if let Some(mode) = mode_of(rest) {
        Footer::Mode(mode)
    } else if is_shell(rest) {
        Footer::Shell
    } else {
        Footer::Unknown
    }
}

/// The row after at most two spaces, else `None`.
fn after_indent(row: &str) -> Option<&str> {
    let rest = row.trim_start_matches(js_space);
    let indent = row.strip_suffix(rest)?;
    (indent.chars().count() <= 2).then_some(rest)
}

/// `text` without `token` at its start; only ASCII letters match in either case.
fn strip_ci<'a>(text: &'a str, token: &str) -> Option<&'a str> {
    let head = text.get(..token.len())?;
    if head.eq_ignore_ascii_case(token) {
        text.get(token.len()..)
    } else {
        None
    }
}

/// The mode a row names after its optional vim mark and glyphs.
fn mode_of(row: &str) -> Option<Mode> {
    let rest = strip_ci(row, INSERT)
        .or_else(|| strip_ci(row, NORMAL))
        .map_or(row, |rest| rest.trim_start_matches(js_space));
    let bare = rest.trim_start_matches(['\u{23f5}', '\u{23f8}']);
    let rest = if bare.len() == rest.len() {
        rest
    } else {
        bare.trim_start_matches(js_space)
    };
    let tokens = [
        ("auto mode", Mode::Auto),
        ("manual mode", Mode::Manual),
        ("accept edits", Mode::AcceptEdits),
        ("plan mode", Mode::Plan),
        ("don't ask", Mode::DontAsk),
        ("don\u{2019}t ask", Mode::DontAsk),
    ];
    tokens
        .into_iter()
        .find_map(|(token, mode)| strip_ci(rest, token).map(|_| mode))
        .or_else(|| is_bypass(rest).then_some(Mode::BypassPermissions))
}

/// The whole word `bypass` or `bypassPermissions`: `bypass.js` and `bypassing` are not it.
fn is_bypass(text: &str) -> bool {
    let Some(rest) = strip_ci(text, "bypass") else {
        return false;
    };
    let ends = |rest: &str| rest.chars().next().is_none_or(js_space);
    ends(rest) || strip_ci(rest, "permissions").is_some_and(ends)
}

/// The footer of the `!` box, matched with its case.
fn is_shell(row: &str) -> bool {
    row.strip_prefix(INSERT)
        .map_or(row, |rest| rest.trim_start_matches(js_space))
        .starts_with("! for shell mode")
}

#[cfg(test)]
mod tests;
