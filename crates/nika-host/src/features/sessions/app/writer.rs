//! [`GuardedWriter`]: the one road to an agent's terminal.
//!
//! Every byte for a program is queued under the gate of its terminal: one short lock, under which
//! a stroke is checked and queued as one write, in one step. So nothing a person types, and no
//! interrupt, comes between a check and its write. A person's bytes pass the same gate, with no
//! check but the end.
//!
//! Nothing waits under the gate: the gap after an Escape, a full input queue and, for a stroke
//! sent on a reading, output that no reading shows yet are waited for outside it, and then every
//! check is made again. The gate is the outermost lock: under it the
//! locks of the terminal and the interrupt slot are taken for a moment each, and code that holds
//! one of them never takes the gate.
//!
//! A model that hangs in a call of the holder's own keeps the lock, or the slot, for ever: that
//! agent then answers `busy-switching` or `stopping` until it ends. It fails closed.
//!
//! A stroke of nika's own rests on a reading, and its stamp is the number of writes the gate had
//! let through before the screen was read: any write since, a person's included, refuses it. It
//! also goes out only while the newest reading shows all the output that has arrived; what is
//! still on its way to nika is not seen. A person's own keys that need no reading, and their
//! Escape, rest on no reading and do not wait.
//!
//! The Escape of an interrupt ends the typing it interrupts: the gate counts these Escapes, and
//! one more than the holder of the lock knows of refuses all that this holder still sends. The
//! Escape that ends a turn goes out only while the newest reading shows a turn.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::error::ConflictReason;

pub(crate) use self::command::type_command;
use self::gap::Gap;
pub(super) use self::gap::Stamp;
pub(crate) use self::hands::{Editor, Hands, Held, Interrupt, OwnStroke, Taken};
use self::lock::Locks;
pub(crate) use self::lock::Wait;
use self::rate::Rate;
use super::terminal::Terminal;
use crate::features::sessions::domain::press::{NamedKey, Stroke, may_press};
use crate::features::sessions::domain::refused::Refused;
use crate::features::sessions::domain::terminal::TermIoError;
use crate::shared::clock::Clock;

mod command;
mod exit;
mod gap;
mod hands;
mod lock;
mod look;
mod rate;

/// How old a reading may be when its stroke goes out.
const READING_AGE: Duration = Duration::from_secs(1);

/// How long after a rating nika sends no Escape of its own.
const UNDO_HOLD: Duration = Duration::from_secs(4);

/// How often the gap after an Escape is looked at again.
const LOOK: Duration = Duration::from_millis(5);

/// The last byte of a person's input that is, or ends with, the Escape key.
const ESC: u8 = 0x1b;

/// The right to queue bytes for a program. Only this module makes one.
#[derive(Debug)]
pub(crate) struct Permit(());

#[cfg(test)]
impl Permit {
    /// For the tests of the terminal's queue.
    pub(super) const fn for_test() -> Self {
        Self(())
    }
}

/// What stands between a check and its write: one for each terminal.
#[derive(Default)]
pub(super) struct Gate {
    seen: Mutex<Seen>,
    /// The writer's clock, once the terminal has its writer.
    clock: OnceLock<Arc<dyn Clock>>,
}

/// What has gone through the gate.
#[derive(Debug, Default)]
struct Seen {
    /// Writes queued so far.
    seq: u64,
    /// The last Escape that a writer sent, or a person ended their input with.
    escape: Option<Arc<Stamp>>,
    /// The last Escape of an interrupt.
    interrupt_escape: Option<Arc<Stamp>>,
    /// How many Escapes interrupts have sent.
    interrupts: u64,
    /// Since when nika sends no Escape of its own.
    undo_from: Option<Instant>,
}

impl Gate {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        // Each field is set in one step, so a panic leaves them whole.
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Terminal {
    /// Queues what a person types in a view of the terminal, waiting for room for the hang limit
    /// at most. A person never waits for an Escape; input that ends in one starts its gap for
    /// nika's next stroke.
    ///
    /// # Errors
    ///
    /// [`TermIoError::Closed`] after the end; [`TermIoError::Full`] when the program does not
    /// read.
    pub(crate) fn person_typed(&self, bytes: &[u8]) -> Result<(), TermIoError> {
        let deadline = Instant::now() + self.hang();
        loop {
            {
                let mut seen = self.gate().seen();
                match self.type_raw(&Permit(()), bytes) {
                    Ok(()) => {
                        seen.seq += 1;
                        let clock = self.gate().clock.get();
                        if let Some(clock) = clock.filter(|_| bytes.ends_with(&[ESC])) {
                            let stamp = Stamp::new(Arc::clone(clock));
                            self.mark(&stamp);
                            seen.escape = Some(stamp);
                        }
                        return Ok(());
                    }
                    Err(TermIoError::Full) => {}
                    Err(closed) => return Err(closed),
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(TermIoError::Full);
            }
            self.wait_room(bytes.len(), left)?;
        }
    }
}

/// Who sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hand {
    /// The holder of the lock, who knows of this many Escapes of interrupts.
    Held { interrupts: u64 },
    /// An interrupt, with a stroke that needs no turn.
    Interrupt,
    /// An interrupt that ends the running turn. It waits for unread output until this moment.
    Turn { until: Instant },
}

/// What one pass of the gate came to.
enum Passed {
    Sent,
    /// Output has arrived that the newest reading does not show.
    Behind,
    /// An Escape is too near.
    Gap(Gap),
    /// The input queue has no room.
    Full,
}

/// One agent's writer, made with its terminal.
pub(crate) struct GuardedWriter {
    terminal: Arc<Terminal>,
    clock: Arc<dyn Clock>,
    locks: Locks,
    rate: Rate,
    editor: Mutex<Editor>,
    /// When `/exit` last went out.
    exit_at: Mutex<Option<Instant>>,
    #[cfg(test)]
    hooks: hooks::Hooks,
}

/// What is left of `span` since `at`; `None` when it is over, or `at` never was.
fn left_of(at: Option<Instant>, now: Instant, span: Duration) -> Option<Duration> {
    let left = span.checked_sub(now.saturating_duration_since(at?))?;
    (!left.is_zero()).then_some(left)
}

const fn why(reason: ConflictReason) -> Refused {
    Refused::Why(reason)
}

impl GuardedWriter {
    /// The writer of `terminal`, which measures time with `clock`.
    pub(crate) fn new(terminal: Arc<Terminal>, clock: Arc<dyn Clock>) -> Self {
        // A terminal has one writer, so its gate has one clock.
        let _ = terminal.gate().clock.set(Arc::clone(&clock));
        Self {
            terminal,
            clock,
            locks: Locks::default(),
            rate: Rate::default(),
            editor: Mutex::new(Editor::Unknown),
            exit_at: Mutex::default(),
            #[cfg(test)]
            hooks: hooks::Hooks::default(),
        }
    }

    /// The terminal it writes to.
    pub(crate) const fn terminal(&self) -> &Arc<Terminal> {
        &self.terminal
    }

    /// Takes the agent's lock.
    ///
    /// # Errors
    ///
    /// `ended`, or `busy-switching` when the lock is not free within `wait`.
    pub(crate) fn hold(&self, wait: Wait) -> Result<Held<'_>, Refused> {
        let ended = || self.terminal.ended();
        let lock = self.locks.take(wait, self.clock.as_ref(), ended);
        let lock = lock.map_err(why)?;
        Ok(Held {
            writer: self,
            interrupts: self.interrupts(),
            _lock: lock,
        })
    }

    /// How many Escapes interrupts have sent.
    fn interrupts(&self) -> u64 {
        self.terminal.gate().seen().interrupts
    }

    /// Takes the interrupt slot.
    ///
    /// # Errors
    ///
    /// `ended`, or `stopping` while an interrupt runs.
    pub(crate) fn interrupt(&self) -> Result<Interrupt<'_>, Refused> {
        self.alive()?;
        let slot = self.locks.interrupt();
        let slot = slot.ok_or(why(ConflictReason::Stopping))?;
        Ok(Interrupt {
            writer: self,
            // With the slot taken: from now on only this interrupt adds to the count.
            before: self.interrupts(),
            _slot: slot,
        })
    }

    /// Counts one request of the agent's keys.
    ///
    /// # Errors
    ///
    /// [`Refused::Rate`] for one more than 20 in a second.
    pub(crate) fn count_request(&self) -> Result<(), Refused> {
        let counted = self.rate.count(self.clock.now());
        counted.then_some(()).ok_or(Refused::Rate)
    }

    /// No Escape of nika's own goes out for 4 s: it would take a rating back.
    pub(crate) fn hold_undo(&self) {
        self.terminal.gate().seen().undo_from = Some(self.clock.now());
    }

    /// What the input editor is.
    pub(crate) fn editor(&self) -> Editor {
        *self.editor.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what a caller has proven about the input editor.
    pub(crate) fn learned(&self, editor: Editor) {
        *self.editor.lock().unwrap_or_else(PoisonError::into_inner) = editor;
    }

    fn alive(&self) -> Result<(), Refused> {
        let ended = self.terminal.ended();
        (!ended).then_some(()).ok_or(why(ConflictReason::Ended))
    }

    /// Sends `stroke` through the gate, waiting outside it for what only needs time.
    fn pass(&self, hand: Hand, on: Option<&Taken>, stroke: Stroke<'_>) -> Result<(), Refused> {
        let bytes = stroke.bytes().ok_or(Refused::Unavailable)?;
        let limit = self.terminal.hang();
        let mut full_since = None;
        let mut unwritten_since = None;
        loop {
            match self.gate(hand, on, stroke, &bytes)? {
                Passed::Sent => return Ok(()),
                Passed::Behind => {
                    if matches!(hand, Hand::Turn { until } if self.clock.now() >= until) {
                        return Err(why(ConflictReason::ScreenChanged));
                    }
                    self.catch_up()?;
                }
                Passed::Gap(Gap::Left(left)) => thread::sleep(left.min(LOOK)),
                Passed::Gap(Gap::Unwritten) => {
                    let since = *unwritten_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= limit {
                        return Err(Refused::Unavailable);
                    }
                    thread::sleep(LOOK);
                }
                Passed::Full => {
                    let since = *full_since.get_or_insert_with(Instant::now);
                    let left = limit.saturating_sub(since.elapsed());
                    if left.is_zero() {
                        return Err(Refused::Unavailable);
                    }
                    self.room(bytes.len(), left)?;
                }
            }
        }
    }

    fn room(&self, bytes: usize, limit: Duration) -> Result<(), Refused> {
        let room = self.terminal.wait_room(bytes, limit);
        room.map_err(|lost| match lost {
            TermIoError::Closed => why(ConflictReason::Ended),
            TermIoError::Full => Refused::Unavailable,
        })
    }

    /// The gate: every check and the write, in one hold.
    fn gate(
        &self,
        hand: Hand,
        on: Option<&Taken>,
        stroke: Stroke<'_>,
        bytes: &[u8],
    ) -> Result<Passed, Refused> {
        let mut seen = self.terminal.gate().seen();
        let now = self.clock.now();
        self.alive()?;
        if self.interrupted(hand, &seen, now) {
            return Err(why(ConflictReason::NotIdle));
        }
        if let Some(gap) = seen.escape.as_ref().and_then(|escape| escape.gap(now)) {
            return Ok(Passed::Gap(gap));
        }
        let escape = matches!(stroke, Stroke::Key(NamedKey::Escape));
        if let Some(on) = on {
            if !self.unchanged(&seen, hand, on, stroke, now)? {
                return Ok(Passed::Behind);
            }
            if escape && left_of(seen.undo_from, now, UNDO_HOLD).is_some() {
                return Err(why(ConflictReason::SurveyUndo));
            }
        }
        may_press(&stroke, on.map(|on| &on.reading))?;
        #[cfg(test)]
        self.hooks.fire_in_gate();
        match self.terminal.type_raw(&Permit(()), bytes) {
            Ok(()) => {}
            Err(TermIoError::Full) => return Ok(Passed::Full),
            Err(TermIoError::Closed) => return Err(why(ConflictReason::Ended)),
        }
        seen.seq += 1;
        if escape {
            let stamp = Stamp::new(Arc::clone(&self.clock));
            self.terminal.mark(&stamp);
            if !matches!(hand, Hand::Held { .. }) {
                seen.interrupt_escape = Some(Arc::clone(&stamp));
                seen.interrupts += 1;
            }
            seen.escape = Some(stamp);
        }
        Ok(Passed::Sent)
    }

    /// Whether an interrupt stands against `hand`: one runs, its Escape is still near, or one has
    /// come since the holder took the lock.
    fn interrupted(&self, hand: Hand, seen: &Seen, now: Instant) -> bool {
        let Hand::Held { interrupts } = hand else {
            return false;
        };
        let near = seen.interrupt_escape.as_ref();
        interrupts != seen.interrupts
            || self.locks.interrupting()
            || near.is_some_and(|escape| escape.gap(now).is_some())
    }
}

#[cfg(test)]
mod hooks;
// Two attributes: clippy knows test code by `cfg(test)` alone.
#[cfg(test)]
#[cfg(feature = "test-fakes")]
pub(super) mod tests;
