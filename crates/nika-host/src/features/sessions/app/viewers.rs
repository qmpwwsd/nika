//! [`Viewer`]: one of several that watch an agent's [`Terminal`], each with its own bounded queue
//! of output, and what each may claim of the terminal's size. What the viewers share with the
//! terminal's threads is in `terminal/views.rs`.
//!
//! The newest claim that is still there sets the size. Opening a view, [`Viewer::resize`],
//! [`Terminal::claim_app`] and typed input are claims. All app views and `claim_app` share one.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use super::terminal::Terminal;
use crate::features::sessions::domain::terminal::{TermIoError, TermSize, View};

/// Viewers of one terminal, at most.
pub(crate) const VIEWERS_MAX: usize = 8;

/// Filtered bytes queued for one viewer, at most. A queue that would pass it is emptied.
///
/// They are kept in 15 items at most: two neighbours together hold more than [`CHUNK_MAX`]
/// bytes, or the second would have joined the first, and 8 such pairs pass this bound.
pub(crate) const QUEUE_MAX: usize = 262_144;

/// The bytes of one [`Next::Out`], and of one item of the queue, at most. Items that join may
/// reach it. The output of one filter call that is longer is not cut: it is an item and an `Out`
/// of its own.
pub(crate) const CHUNK_MAX: usize = 32_768;

/// Why a viewer gets nothing more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndReason {
    /// The program has ended and all its output was given.
    Exited,
    /// The screen is unavailable.
    Unavailable,
}

/// What [`Viewer::next`] gives. It holds screen text: `Debug` gives its lengths.
#[derive(PartialEq, Eq)]
pub(crate) enum Next {
    /// The bytes that draw the whole screen anew.
    Repaint {
        /// The size the screen has.
        size: TermSize,
        /// What draws it.
        bytes: Vec<u8>,
    },
    /// Output since the last one.
    Out(Vec<u8>),
    /// Nothing came in time.
    Idle,
    /// Nothing will come.
    End(EndReason),
}

impl fmt::Debug for Next {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Repaint { size, bytes } => f
                .debug_struct("Repaint")
                .field("size", size)
                .field("bytes", &bytes.len())
                .finish(),
            Self::Out(bytes) => f.debug_tuple("Out").field(&bytes.len()).finish(),
            Self::Idle => f.write_str("Idle"),
            Self::End(reason) => f.debug_tuple("End").field(reason).finish(),
        }
    }
}

/// Why a terminal cannot be watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatchError {
    /// The screen is unavailable.
    Unavailable,
    /// The terminal has ended.
    Ended,
    /// It has [`VIEWERS_MAX`] viewers.
    Full,
}

/// Why a claim was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClaimError {
    /// The screen is unavailable.
    Unavailable,
    /// The terminal has ended.
    Ended,
    /// No app view is open, so nobody would give the claim back.
    NoView,
}

/// One that watches a terminal. Dropping it leaves and gives up its claim; it never waits for the
/// screen model.
#[derive(Debug)]
pub(crate) struct Viewer {
    terminal: Arc<Terminal>,
    id: u64,
}

impl Terminal {
    /// A new viewer of `view`, which claims `size`.
    ///
    /// # Errors
    ///
    /// [`WatchError`]: the screen is unavailable, the terminal has ended or it is full.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T10 streams a viewer over the channel")
    )]
    pub(crate) fn watch(
        self: &Arc<Self>,
        view: View,
        size: TermSize,
    ) -> Result<Viewer, WatchError> {
        let id = self.join(view, size)?;
        Ok(Viewer {
            terminal: Arc::clone(self),
            id,
        })
    }
}

impl Viewer {
    /// The next thing for this viewer, waiting `wait` at most. The first is a repaint, and so is
    /// the next after a change of size and after the viewer fell behind. An [`Next::End`] stays.
    ///
    /// It is made for one thread at a time: two that call it on one viewer share its output.
    ///
    /// It calls the model's `resize` and makes a repaint on the caller's thread. Cost: a model
    /// that hangs in such a call keeps this one thread for ever, and no limit ends it; every
    /// other viewer still gets [`EndReason::Unavailable`]. A call of the model that has begun is
    /// not bounded by `wait`, and claims that follow each other without a pause can hold it past
    /// `wait` too.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T10 streams a viewer over the channel")
    )]
    pub(crate) fn next(&self, wait: Duration) -> Next {
        self.terminal.next_for(self.id, wait)
    }

    /// Claims `size` for this viewer.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T10 takes a client's size frames")
    )]
    pub(crate) fn resize(&self, size: TermSize) {
        self.terminal.claim_for(self.id, Some(size));
    }

    /// Passes `bytes` to the program. Unless they are only reports of the mouse or of a lost
    /// focus, they claim the size this viewer gave last.
    ///
    /// # Errors
    ///
    /// [`TermIoError`] as [`Terminal::type_raw`] gives it.
    #[cfg_attr(not(test), expect(dead_code, reason = "E4.3 T2 types through it"))]
    pub(crate) fn typed(&self, bytes: &[u8]) -> Result<(), TermIoError> {
        if is_claim(bytes) {
            self.terminal.claim_for(self.id, None);
        }
        self.terminal.type_raw(bytes)
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.terminal.leave(self.id);
    }
}

/// Whether typed `input` claims the size: false when it is empty or only mouse reports
/// (`ESC [ < … M` or `m`, `ESC [ M` and three characters) and `ESC [ O` (focus lost). A report
/// that is cut claims.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "E4.3 T2 types through a viewer")
)]
pub(crate) fn is_claim(mut input: &[u8]) -> bool {
    while !input.is_empty() {
        match after_report(input) {
            Some(rest) => input = rest,
            None => return true,
        }
    }
    false
}

/// What follows the report `input` starts with; `None` when it starts with no whole one.
fn after_report(input: &[u8]) -> Option<&[u8]> {
    let (kind, mut rest) = input.strip_prefix(b"\x1b[")?.split_first()?;
    match kind {
        b'O' => Some(rest),
        b'M' => {
            for _ in 0..3 {
                rest = after_character(rest)?;
            }
            Some(rest)
        }
        b'<' => {
            let end = rest
                .iter()
                .position(|byte| !(byte.is_ascii_digit() || *byte == b';'))?;
            match rest.get(end..)?.split_first()? {
                (b'M' | b'm', rest) => Some(rest),
                _ => None,
            }
        }
        _ => None,
    }
}

/// What follows the first character of an X10 report: one byte, or the two of UTF-8 that mode
/// 1005 sends for a coordinate past 95.
fn after_character(input: &[u8]) -> Option<&[u8]> {
    match input {
        [0xc2..=0xdf, 0x80..=0xbf, rest @ ..] => Some(rest),
        [byte, rest @ ..] if *byte != 0x1b => Some(rest),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
