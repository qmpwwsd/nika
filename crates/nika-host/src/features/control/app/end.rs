//! `session.end`: ends a session the clean way. It declines or interrupts what is open, types
//! `/exit` and waits for the process to go.
//!
//! It holds the agent's lock for all of it, and the interrupt slot only while its Escapes go out,
//! so that a Stop of the user still works while it types.
//!
//! It presses Enter only on a reading that shows no turn. A turn that shows only between that
//! reading and the write of the Enter is not seen: Claude then queues the `/exit`.
//!
//! When Claude stays after `/exit`, the app's user may force the end: the program's process
//! group, or its job on Windows, is ended (see `force_end`).

use std::thread;
use std::time::Duration;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use serde_json::{Map, Value, json};

use super::stop::{Unstopped, interrupt_turn};
use super::{ControlService, refused};
use crate::features::sessions::{
    Ask, FooterRead, GuardedWriter, Hands, Held, Interrupt, NamedKey, Reading, Refused, Stroke,
    Wait, type_command,
};
use crate::shared::pipeline::refusal;

/// How often the screen is read for an Escape while it changes under it.
const ROUNDS: u8 = 5;

/// How long Claude has to draw what follows from an Escape.
const AFTER_ESCAPE: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_millis(5);

/// How long the process has to end after `/exit`.
const EXIT_WAIT: Duration = Duration::from_secs(3);

/// How long after the last `/exit` a program that is still there may be ended by force.
const FORCE_AFTER: Duration = Duration::from_secs(10);

/// Who asks to end a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndBy {
    /// The app, whose user has confirmed: it may decline what is open.
    App,
    /// The command line, which answers no question.
    Command,
}

/// Why `/exit` did not go out.
struct Unended {
    why: Refused,
    /// The Escapes that End sent.
    presses: u8,
    /// Whether text of nika's own may still be in the terminal.
    left: bool,
}

impl From<Refused> for Unended {
    /// A refusal before the first Escape.
    fn from(why: Refused) -> Self {
        Self {
            why,
            presses: 0,
            left: false,
        }
    }
}

impl Unended {
    fn answer(self) -> ErrorBody {
        let mut detail = Map::new();
        if self.presses > 0 {
            detail.insert("presses".to_owned(), json!(self.presses));
        }
        if self.left {
            detail.insert("left".to_owned(), json!(true));
        }
        let base = refused(self.why);
        if detail.is_empty() {
            return base;
        }
        ErrorBody {
            detail: Some(Value::Object(detail)),
            ..base
        }
    }
}

impl ControlService {
    /// Ends the session of the agent `id` for `by`: `{"ended": bool}`, which is true only when its
    /// process has ended.
    pub(crate) fn end(&self, id: &AgentId, by: EndBy) -> Result<Value, ErrorBody> {
        let writer = self.sessions.writer(id).ok_or_else(|| self.absent(id))?;
        writer.count_request().map_err(refused)?;
        let held = writer.hold(Wait::No).map_err(refused)?;
        self.end_held(id, &writer, held, by)
    }

    /// Ends the program of the agent `id` by force: `{"ended": bool}`, which is true only when
    /// its process has ended. Only the app may ask, and only once [`FORCE_AFTER`] has passed
    /// since the last `/exit` that this host typed into the agent. It types nothing and takes
    /// neither the agent's lock nor the interrupt slot, so it works while an End still waits.
    ///
    /// A program that left the agent's process group (`setsid`, `setpgid`) is not reached and
    /// lives on.
    pub(crate) fn force_end(&self, id: &AgentId, by: EndBy) -> Result<Value, ErrorBody> {
        if by != EndBy::App {
            return Err(refusal(ErrorCode::Forbidden));
        }
        let writer = self.sessions.writer(id).ok_or_else(|| self.absent(id))?;
        writer.count_request().map_err(refused)?;
        let due = writer
            .exit_typed_at()
            .is_some_and(|at| writer.now().saturating_duration_since(at) >= FORCE_AFTER);
        if !due {
            return Err(refused(Refused::Why(ConflictReason::NotEndedYet)));
        }
        if !self.sessions.is_live(id) {
            return Err(refused(Refused::Why(ConflictReason::Ended)));
        }
        self.sessions.force_end(id).map_err(refused)?;
        Ok(json!({"ended": self.sessions.wait_end(id, EXIT_WAIT)}))
    }

    /// [`end`](Self::end) with the lock `held`, which it keeps until it answers.
    pub(super) fn end_held(
        &self,
        id: &AgentId,
        writer: &GuardedWriter,
        mut held: Held<'_>,
        by: EndBy,
    ) -> Result<Value, ErrorBody> {
        let presses = clear_way(writer, &mut held, by).map_err(Unended::answer)?;
        type_exit(writer, &held, presses).map_err(Unended::answer)?;
        Ok(json!({"ended": self.sessions.wait_end(id, EXIT_WAIT)}))
    }
}

/// Declines or interrupts what is open, and gives how many Escapes that took. The interrupt slot
/// is free again when it returns, and `held` types on after those Escapes only.
fn clear_way(writer: &GuardedWriter, held: &mut Held<'_>, by: EndBy) -> Result<u8, Unended> {
    let interrupt = writer.interrupt().map_err(|why| match why {
        // A Stop runs: the session is not idle.
        Refused::Why(ConflictReason::Stopping) => Refused::Why(ConflictReason::NotIdle),
        other => other,
    })?;
    let presses = open_way(&interrupt, by)?;
    if presses > 0 {
        settle(&interrupt, by).map_err(|why| Unended {
            why,
            presses,
            left: false,
        })?;
    }
    held.type_on_after(&interrupt);
    Ok(presses)
}

fn open_way(hands: &Interrupt<'_>, by: EndBy) -> Result<u8, Unended> {
    for _ in 0..ROUNDS {
        let on = hands.read()?;
        may_end(&on, by)?;
        // The command line was refused above when anything is asked.
        if on.asks() {
            match hands.send(on, Stroke::Key(NamedKey::Escape)) {
                Err(Refused::Why(ConflictReason::ScreenChanged)) => continue,
                sent => {
                    sent?;
                    return Ok(1);
                }
            }
        }
        if !on.busy {
            return Ok(0);
        }
        match interrupt_turn(hands, &|on| may_end(on, by)) {
            Ok(presses) => return Ok(presses),
            // The turn ended or asks by now: look again, and `may_end` decides.
            Err(Unstopped {
                why:
                    Refused::Why(
                        ConflictReason::NotBusy
                        | ConflictReason::PromptOpen
                        | ConflictReason::ScreenUnclear,
                    ),
                presses: 0,
            }) => {}
            Err(Unstopped { why, presses }) => {
                return Err(Unended {
                    why,
                    presses,
                    left: false,
                });
            }
        }
    }
    Err(Refused::Why(ConflictReason::ScreenChanged).into())
}

/// Waits for what the Escapes do, and looks.
fn settle(hands: &Interrupt<'_>, by: EndBy) -> Result<(), Refused> {
    let until = hands.now() + AFTER_ESCAPE;
    while hands.now() < until {
        thread::sleep(LOOK);
    }
    let on = hands.read()?;
    if by == EndBy::App && unclear(&on) {
        return Err(Refused::Why(ConflictReason::ModeUnknown));
    }
    Ok(())
}

/// Types `/exit`, once two looks say that Claude waits for a message.
fn type_exit(writer: &GuardedWriter, held: &Held<'_>, presses: u8) -> Result<(), Unended> {
    let unended = |why, left| Unended { why, presses, left };
    let idle = held.read_idle().map_err(|why| unended(why, false))?;
    if idle.is_none() {
        return Err(unended(Refused::Why(ConflictReason::NotIdle), false));
    }
    type_command(held, "/exit", &still_idle).map_err(|not| unended(not.why, not.left))?;
    writer.exit_typed();
    Ok(())
}

/// The last look before Enter: no turn has started since the two idle looks.
fn still_idle(on: &Reading) -> Result<(), Refused> {
    if on.busy {
        return Err(Refused::Why(ConflictReason::NotIdle));
    }
    Ok(())
}

/// Whether `by` may go on over `on`.
fn may_end(on: &Reading, by: EndBy) -> Result<(), Refused> {
    let why = match by {
        EndBy::Command if on.asks() || on.footer == FooterRead::Unknown => {
            ConflictReason::PromptOpen
        }
        EndBy::App if notes_open(on) => ConflictReason::NotesOpen,
        EndBy::App if unclear(on) => ConflictReason::ModeUnknown,
        _ => return Ok(()),
    };
    Err(Refused::Why(why))
}

fn notes_open(on: &Reading) -> bool {
    matches!(
        on.ask,
        Some(
            Ask::Dialog {
                notes_open: true,
                ..
            } | Ask::Unread { notes_open: true }
        )
    )
}

/// A screen that no Escape of End goes to: Claude's own confirm, or one with nothing to tell what
/// an Escape would do.
fn unclear(on: &Reading) -> bool {
    let nothing_known = on.ask.is_none() && on.footer == FooterRead::Unknown && on.input.is_none();
    on.ask == Some(Ask::Confirm) || nothing_known
}

// Two attributes: clippy knows test code by `cfg(test)` alone.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod tests;
