//! The press table: the one rule for what may go to an agent's terminal. No op has a copy of it.
//!
//! An answer (Enter, Shift-Tab, a digit, a text with a numeric character, a paste, and every input
//! that no row names) can answer a question, so it needs a reading of the screen. A plain stroke
//! needs none.
//! A stroke that is not one nika sends, such as a text with a control character, has no bytes and
//! is refused: as a text it would otherwise be an Enter that nobody looked at.

use std::borrow::Cow;
use std::fmt;

use nika_kernel::error::ConflictReason;
pub(crate) use nika_screen::keys::{
    CHUNK_CHARS, InputPiece, KEYS_MAX, LiveInput, NamedKey, PASTE_MAX, TEXT_MAX, bracketed, chunks,
    classify, paste_text, typed_text,
};

use super::reading::{Ask, FooterRead, Reading};
use super::refused::Refused;

#[cfg(test)]
mod tests;

/// One write to the terminal. `Debug` gives the kind and the length.
#[derive(Clone, Copy)]
pub(crate) enum Stroke<'a> {
    /// A named key.
    Key(NamedKey),
    /// The digit 0 to 9.
    Digit(u8),
    /// Typed text of 1 to [`CHUNK_CHARS`] characters, none of them a control.
    Text(&'a str),
    /// A text that [`paste_text`] left as it is, sent as a bracketed paste.
    Paste(&'a str),
    /// A paste of one line while Claude has no bracketed paste: the text alone, checked as any
    /// paste.
    RawPaste(&'a str),
}

impl fmt::Debug for Stroke<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(_) => f.write_str("Key"),
            Self::Digit(_) => f.write_str("Digit"),
            Self::Text(text) => write!(f, "Text({} chars)", text.chars().count()),
            Self::Paste(text) => write!(f, "Paste({} chars)", text.chars().count()),
            Self::RawPaste(text) => write!(f, "RawPaste({} chars)", text.chars().count()),
        }
    }
}

impl<'a> Stroke<'a> {
    /// What goes to the terminal; `None` for a stroke nika never sends.
    pub(crate) fn bytes(self) -> Option<Cow<'a, [u8]>> {
        match self {
            Self::Key(key) => Some(Cow::Borrowed(key.bytes())),
            Self::Digit(digit @ 0..=9) => Some(Cow::Owned(vec![b'0' + digit])),
            Self::Text(text) if is_typed(text) => Some(Cow::Borrowed(text.as_bytes())),
            Self::Paste(text) if paste_text(text).as_deref() == Some(text) => {
                Some(Cow::Owned(bracketed(text)))
            }
            Self::RawPaste(text) if is_one_line_paste(text) => Some(Cow::Borrowed(text.as_bytes())),
            Self::Digit(_) | Self::Text(_) | Self::Paste(_) | Self::RawPaste(_) => None,
        }
    }
}

/// Whether `text` is typed text only: not empty, not too long and with no key inside it.
fn is_typed(text: &str) -> bool {
    !text.is_empty() && text.chars().count() <= CHUNK_CHARS && !text.chars().any(char::is_control)
}

/// Whether `text` can go as it is: [`paste_text`] leaves it so, and it has no line end or tab,
/// which would be a key without bracketed paste.
fn is_one_line_paste(text: &str) -> bool {
    !text.contains(['\n', '\t']) && paste_text(text).as_deref() == Some(text)
}

/// The keys of the row "Plain".
pub(crate) const PLAIN: &[NamedKey] = &[
    NamedKey::Up,
    NamedKey::Down,
    NamedKey::Left,
    NamedKey::Right,
    NamedKey::Home,
    NamedKey::End,
    NamedKey::PPage,
    NamedKey::NPage,
    NamedKey::CtrlHome,
    NamedKey::CtrlEnd,
    NamedKey::Tab,
    NamedKey::BSpace,
    NamedKey::Dc,
    NamedKey::CtrlA,
    NamedKey::CtrlC,
    NamedKey::CtrlE,
    NamedKey::CtrlK,
    NamedKey::CtrlL,
    NamedKey::CtrlR,
    NamedKey::CtrlU,
    NamedKey::CtrlW,
    NamedKey::Escape,
];

/// Whether `stroke` needs a fresh reading before it.
pub(crate) fn needs_reading(stroke: &Stroke<'_>) -> bool {
    needs_reading_by(PLAIN, stroke)
}

/// [`needs_reading`] with `plain` as the keys of the row "Plain".
fn needs_reading_by(plain: &[NamedKey], stroke: &Stroke<'_>) -> bool {
    match stroke {
        Stroke::Key(key) => !plain.contains(key),
        // Claude also takes a full-width digit of a Japanese input method as a digit.
        Stroke::Text(text) => !is_typed(text) || text.chars().any(char::is_numeric),
        Stroke::Digit(_) | Stroke::Paste(_) | Stroke::RawPaste(_) => true,
    }
}

/// The table's last column. `None` is "the screen was not read".
///
/// # Errors
///
/// [`Refused`]: the stroke is not one nika sends, it needs a reading that is not there, or what
/// the screen shows must be answered in the terminal.
pub(crate) fn may_press(stroke: &Stroke<'_>, reading: Option<&Reading>) -> Result<(), Refused> {
    may_press_by(PLAIN, stroke, reading)
}

fn may_press_by(
    plain: &[NamedKey],
    stroke: &Stroke<'_>,
    reading: Option<&Reading>,
) -> Result<(), Refused> {
    stroke.bytes().ok_or(Refused::Unavailable)?;
    if !needs_reading_by(plain, stroke) {
        return Ok(());
    }
    let reading = reading.ok_or(Refused::Unavailable)?;
    if let Some(Ask::Prompt { bypass }) = reading.ask
        && (bypass || reading.bypass_window)
    {
        return Err(Refused::Why(ConflictReason::BypassPrompt));
    }
    // A dialog reads its whole self, which can be taller than the window.
    if matches!(reading.ask, Some(Ask::Dialog { bypass: true, .. })) {
        return Err(Refused::Why(ConflictReason::ScreenUnclear));
    }
    // A question takes the keys whatever the last row says.
    let unread = reading.footer == FooterRead::Unknown
        || matches!(
            reading.ask,
            Some(Ask::Confirm | Ask::Dialog { .. } | Ask::Unread { .. })
        );
    if reading.bypass_window && unread {
        return Err(Refused::Why(ConflictReason::ScreenUnclear));
    }
    Ok(())
}
