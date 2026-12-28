//! `session.stop`: the Escape that interrupts a working Claude. It takes the interrupt slot and not
//! the agent's lock, so it works while another op types, and that op types no more.
//!
//! An Escape that finds a question declines it, so each one goes out only after a reading that
//! shows a turn and nothing asked.

use std::time::{Duration, Instant};

use nika_kernel::error::{ConflictReason, ErrorBody};
use nika_kernel::ids::AgentId;
use serde_json::{Value, json};

use super::{ControlService, refused};
use crate::features::sessions::{
    Ask, FooterRead, GuardedWriter, Hands, Interrupt, Reading, Refused, VimRead,
};

/// How often the screen is read for one Escape while it changes before the gate.
const ROUNDS: u8 = 5;

/// How long the rounds of both Escapes may take together.
const ROUNDS_TIME: Duration = Duration::from_secs(3);

/// How often, and how far apart, nika looks whether vim's insert mode has gone.
const LOOKS: u8 = 4;
const LOOK_EVERY: Duration = Duration::from_millis(150);

/// Why a turn was not surely interrupted, and how many Escapes went out before that.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Unstopped {
    pub(super) why: Refused,
    pub(super) presses: u8,
}

impl From<Refused> for Unstopped {
    /// A refusal before the first Escape.
    fn from(why: Refused) -> Self {
        Self { why, presses: 0 }
    }
}

impl ControlService {
    /// Interrupts the turn of the agent `id` and answers with the number of Escapes: two when the
    /// first one only left vim's insert mode. An error after an Escape has the number too.
    pub(crate) fn stop(&self, id: &AgentId) -> Result<Value, ErrorBody> {
        let writer = self.sessions.writer(id).ok_or_else(|| self.absent(id))?;
        match stop_turn(&writer) {
            Ok(presses) => Ok(json!({ "stopped": true, "presses": presses })),
            Err(Unstopped { why, presses }) => Err(ErrorBody {
                detail: (presses > 0).then(|| json!({ "presses": presses })),
                ..refused(why)
            }),
        }
    }
}

fn stop_turn(writer: &GuardedWriter) -> Result<u8, Unstopped> {
    writer.count_request()?;
    interrupt_turn(&writer.interrupt()?, &|_| Ok(()))
}

/// A check of the caller's own on each reading that the first Escape would rest on, on top of
/// those of Stop. It runs first, so that the reason of a refusal is the caller's.
pub(super) type Also<'a> = &'a dyn Fn(&Reading) -> Result<(), Refused>;

/// Interrupts the turn and gives the number of Escapes that went out. It never sends a third.
///
/// # Errors
///
/// [`Unstopped`], with the number of Escapes that went out: none, or the first one alone.
pub(super) fn interrupt_turn(hands: &Interrupt<'_>, also: Also<'_>) -> Result<u8, Unstopped> {
    let until = hands.now() + ROUNDS_TIME;
    if first_escape(hands, until, also)? {
        second_escape(hands, until).map_err(|why| Unstopped { why, presses: 1 })
    } else {
        Ok(1)
    }
}

/// The rounds of one Escape: the first one, and no other one that would begin after `until`.
fn rounds(hands: &Interrupt<'_>, until: Instant) -> impl Iterator<Item = u8> {
    (0..ROUNDS).take_while(move |&round| round == 0 || hands.now() < until)
}

/// Sends the first Escape; whether it found vim's insert mode, which takes it for itself.
fn first_escape(hands: &Interrupt<'_>, until: Instant, also: Also<'_>) -> Result<bool, Refused> {
    for _ in rounds(hands, until) {
        let on = hands.read()?;
        also(&on).and_then(|()| may_stop(&on))?;
        let insert = in_insert(&on);
        match hands.end_turn(on, until) {
            Err(Refused::Why(ConflictReason::ScreenChanged)) => {}
            sent => return sent.map(|()| insert),
        }
    }
    Err(Refused::Why(ConflictReason::ScreenChanged))
}

/// Sends the second Escape once insert mode has gone, when the turn still runs. Gives the number
/// of both: one when the first ended the turn, or a question has opened since.
fn second_escape(hands: &Interrupt<'_>, until: Instant) -> Result<u8, Refused> {
    let left = |reading: &Reading| !in_insert(reading) || reading.asks();
    for _ in rounds(hands, until) {
        let Some(on) = hands.read_until(LOOKS, LOOK_EVERY, left)? else {
            return Err(Refused::Why(ConflictReason::ModeUnknown));
        };
        match may_stop(&on) {
            Ok(()) => {}
            Err(Refused::Why(ConflictReason::PromptOpen | ConflictReason::NotBusy)) => {
                return Ok(1);
            }
            Err(unclear) => return Err(unclear),
        }
        match hands.end_turn(on, until) {
            Err(Refused::Why(ConflictReason::ScreenChanged)) => {}
            sent => return sent.map(|()| 2),
        }
    }
    Err(Refused::Why(ConflictReason::ScreenChanged))
}

fn in_insert(on: &Reading) -> bool {
    on.vim == Some(VimRead::Insert)
}

/// Whether an Escape would interrupt a turn, and nothing else.
fn may_stop(on: &Reading) -> Result<(), Refused> {
    let why = match on.ask {
        Some(Ask::Prompt { .. } | Ask::Dialog { .. }) => ConflictReason::PromptOpen,
        Some(Ask::Unread { .. } | Ask::Confirm) => ConflictReason::ScreenUnclear,
        None if on.footer == FooterRead::Unknown && on.input.is_none() => {
            ConflictReason::ScreenUnclear
        }
        None if !on.busy => ConflictReason::NotBusy,
        None => return Ok(()),
    };
    Err(Refused::Why(why))
}

// Two attributes: clippy knows test code by `cfg(test)` alone.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod tests;
