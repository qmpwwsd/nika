//! `session.keys`: the user's own text, paste and keys, typed into an agent's terminal. Every
//! write goes through the agent's [`GuardedWriter`], which makes each check against the screen;
//! this op has no check of its own.

use std::fmt;
use std::thread;
use std::time::Duration;

use nika_kernel::error::{ConflictReason, ErrorBody};
use nika_kernel::ids::AgentId;
use serde_json::{Value, json};

use super::{ControlService, refused};
use crate::features::sessions::{
    GuardedWriter, Hands, Held, NamedKey, OwnStroke, Refused, Stroke, Wait, chunks,
};

/// The pause between two chunks of a long text.
const CHUNK_GAP: Duration = Duration::from_millis(300);

/// How long a request waits for the agent's lock.
const LOCK_WAIT: Duration = Duration::from_secs(5);

/// What one request asks to have typed: text or a paste, then keys. `Debug` gives the lengths.
#[derive(Default)]
pub(crate) struct KeysAsk {
    /// A text that `typed_text` took.
    pub(crate) text: Option<String>,
    /// A text that `paste_text` gave.
    pub(crate) paste: Option<String>,
    /// At most `KEYS_MAX` keys.
    pub(crate) keys: Vec<NamedKey>,
}

impl fmt::Debug for KeysAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = |part: &Option<String>| part.as_ref().map(|text| text.chars().count());
        f.debug_struct("KeysAsk")
            .field("text_chars", &length(&self.text))
            .field("paste_chars", &length(&self.paste))
            .field("keys", &self.keys.len())
            .finish()
    }
}

impl ControlService {
    /// Types `ask` into the agent `id` and answers with the number of writes: `sent` means
    /// queued for the terminal, not written to the program.
    ///
    /// The first refused write stops the rest, and the error says how many went out.
    pub(crate) fn keys(&self, id: &AgentId, ask: KeysAsk) -> Result<Value, ErrorBody> {
        let writer = self.sessions.writer(id).ok_or_else(|| self.absent(id))?;
        let mut sent = 0;
        match type_all(&writer, ask, &mut sent) {
            Ok(()) => Ok(json!({ "sent": sent })),
            Err(why) => Err(stopped(why, sent)),
        }
    }
}

/// The error of a request that stopped after `sent` writes.
pub(super) fn stopped(why: Refused, sent: u32) -> ErrorBody {
    ErrorBody {
        detail: Some(json!({ "sent": sent })),
        ..refused(why)
    }
}

/// Counts the request, takes the lock and sends each part of `ask`, adding each write to `sent`.
fn type_all(writer: &GuardedWriter, ask: KeysAsk, sent: &mut u32) -> Result<(), Refused> {
    writer.count_request()?;
    let held = lock(writer)?;
    if let Some(text) = &ask.text {
        type_text(&held, text, sent)?;
    }
    if let Some(text) = &ask.paste {
        paste(&held, text)?;
        *sent += 1;
    }
    for key in ask.keys {
        press(&held, Stroke::Key(key))?;
        *sent += 1;
    }
    Ok(())
}

/// The agent's lock, waited for as long as a request may.
pub(super) fn lock(writer: &GuardedWriter) -> Result<Held<'_>, Refused> {
    writer.hold(Wait::UpTo(LOCK_WAIT))
}

/// Sends `text` in chunks, a pause between two of them.
pub(super) fn type_text(held: &Held<'_>, text: &str, sent: &mut u32) -> Result<(), Refused> {
    for (turn, chunk) in chunks(text).into_iter().enumerate() {
        if turn > 0 {
            thread::sleep(CHUNK_GAP);
        }
        press(held, Stroke::Text(chunk))?;
        *sent += 1;
    }
    Ok(())
}

/// Sends `stroke` as the user's own, or after a fresh reading when it could answer something.
pub(super) fn press(held: &Held<'_>, stroke: Stroke<'_>) -> Result<(), Refused> {
    match OwnStroke::of(stroke) {
        Some(own) => held.send_own(own),
        None => held.send(held.read()?, stroke),
    }
}

/// Sends `text` as a paste: bracketed when Claude takes that, else only a single line, as it is.
pub(super) fn paste(held: &Held<'_>, text: &str) -> Result<(), Refused> {
    let on = held.read()?;
    let stroke = match (on.paste_mode, text.contains(['\n', '\t'])) {
        (true, _) => Stroke::Paste(text),
        (false, false) => Stroke::RawPaste(text),
        (false, true) => return Err(Refused::Why(ConflictReason::PasteMode)),
    };
    held.send(on, stroke)
}

// Two attributes: clippy knows test code by `cfg(test)` alone.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
pub(super) mod tests;
