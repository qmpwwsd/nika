//! `session.input`: what a person types live into the terminal view. `classify` cuts it into
//! pieces, and each goes out as `session.keys` sends its like; this op has no road or check of its
//! own to the terminal.

use nika_kernel::error::{ConflictReason, ErrorBody};
use nika_kernel::ids::AgentId;
use serde_json::{Value, json};

use super::ControlService;
use super::keys::{lock, paste, press, stopped, type_text};
use crate::features::sessions::{
    GuardedWriter, InputPiece, KEYS_MAX, LiveInput, Refused, Stroke, TEXT_MAX, classify,
};
use crate::shared::pipeline::invalid_field;

impl ControlService {
    /// Types `data` into the agent `id` and answers with the number of writes, queued for the
    /// terminal, and of the characters left out.
    ///
    /// The first refused write stops the rest, and the error says how many went out.
    pub(crate) fn input(&self, id: &AgentId, data: &str) -> Result<Value, ErrorBody> {
        let cut = classify(data);
        if let LiveInput::Pieces { pieces, .. } = &cut {
            within_limits(pieces)?;
        }
        let writer = self.sessions.writer(id).ok_or_else(|| self.absent(id))?;
        let mut sent = 0;
        match type_cut(&writer, cut, &mut sent) {
            Ok(dropped) => Ok(json!({ "sent": sent, "dropped": dropped })),
            Err(why) => Err(stopped(why, sent)),
        }
    }
}

/// The limits that `classify` leaves to the op, over the whole request. With them it holds at
/// most 19 pieces, since `classify` joins text over what it drops.
fn within_limits(pieces: &[InputPiece]) -> Result<(), ErrorBody> {
    let (mut keys, mut pastes, mut text_chars) = (0, 0, 0);
    for piece in pieces {
        match piece {
            InputPiece::Text(text) => text_chars += text.chars().count(),
            InputPiece::Key(_) => keys += 1,
            InputPiece::Paste(_) => pastes += 1,
        }
    }
    let why = if keys > KEYS_MAX {
        "must hold at most 8 keys"
    } else if pastes > 1 {
        "must hold at most one paste"
    } else if text_chars > TEXT_MAX {
        "must hold at most 1024 characters of text"
    } else {
        return Ok(());
    };
    Err(invalid_field("data", why))
}

/// Counts the request, takes the lock and sends each piece, adding each write to `sent`. Gives the
/// number of characters left out. A line break that is not alone refuses everything.
fn type_cut(writer: &GuardedWriter, cut: LiveInput, sent: &mut u32) -> Result<usize, Refused> {
    writer.count_request()?;
    let LiveInput::Pieces { pieces, dropped } = cut else {
        return Err(Refused::Why(ConflictReason::PasteMode));
    };
    let held = lock(writer)?;
    for piece in &pieces {
        match piece {
            InputPiece::Text(text) => type_text(&held, text, sent)?,
            InputPiece::Key(key) => {
                press(&held, Stroke::Key(*key))?;
                *sent += 1;
            }
            InputPiece::Paste(text) => {
                paste(&held, text)?;
                *sent += 1;
            }
        }
    }
    Ok(dropped)
}

// Two attributes: clippy knows test code by `cfg(test)` alone.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod tests;
