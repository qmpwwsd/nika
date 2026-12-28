//! The hands that send: the holder of the lock and the interrupt, what they read and what goes
//! out with no reading. Each of their sends ends in the writer's gate.

use std::cell::Cell;
use std::ops::Deref;
use std::sync::Weak;
use std::time::{Duration, Instant};
use std::{ptr, thread};

use super::lock::{Lock, Slot};
use super::{GuardedWriter, Hand, Terminal};
use crate::features::sessions::domain::press::{NamedKey, Stroke, needs_reading};
use crate::features::sessions::domain::reading::Reading;
use crate::features::sessions::domain::refused::Refused;

/// How far apart the two looks of [`Hands::read_idle`] are.
const IDLE_APART: Duration = Duration::from_millis(150);

/// What Claude's input editor is, as far as nika has seen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Editor {
    /// Nothing has shown it yet.
    #[default]
    Unknown,
    /// A typed character has come out as itself.
    Plain,
    /// vim mode; with no `INSERT` on the screen it is in vim's normal mode.
    Vim,
}

/// A reading that a stroke may rest on.
#[derive(Debug)]
pub(crate) struct Taken {
    /// What was on the screen.
    pub(crate) reading: Reading,
    /// The writes the gate had let through before the screen was read.
    pub(super) stamp: u64,
    pub(super) at: Instant,
    pub(super) from: Weak<Terminal>,
}

impl Deref for Taken {
    type Target = Reading;

    fn deref(&self) -> &Reading {
        &self.reading
    }
}

/// A stroke that answers nothing and so needs no reading: it is a person's own key.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OwnStroke<'a>(pub(super) Stroke<'a>);

impl<'a> OwnStroke<'a> {
    /// `None` for a stroke that could answer something.
    pub(crate) fn of(stroke: Stroke<'a>) -> Option<Self> {
        (!needs_reading(&stroke)).then_some(Self(stroke))
    }
}

/// The one lock of a writer, until it drops. It sends nothing more once an interrupt has sent its
/// Escape: the user stopped what this holder types.
pub(crate) struct Held<'a> {
    pub(super) writer: &'a GuardedWriter,
    /// The Escapes of interrupts when the lock was taken.
    pub(super) interrupts: u64,
    pub(super) _lock: Lock<'a>,
}

/// The interrupt slot of a writer, until it drops: it needs no lock.
pub(crate) struct Interrupt<'a> {
    pub(super) writer: &'a GuardedWriter,
    /// The Escapes of the interrupts before it.
    pub(super) before: u64,
    pub(super) _slot: Slot<'a>,
}

/// What [`Held`] and [`Interrupt`] can do.
pub(crate) trait Hands {
    /// Reads the screen after everything typed so far.
    ///
    /// # Errors
    ///
    /// `ended`, or `Unavailable` when the screen cannot be read.
    fn read(&self) -> Result<Taken, Refused>;

    /// Reads until `done` holds, `tries` times at most with `every` between.
    ///
    /// # Errors
    ///
    /// As [`read`](Self::read).
    fn read_until(
        &self,
        tries: u8,
        every: Duration,
        done: impl Fn(&Reading) -> bool,
    ) -> Result<Option<Taken>, Refused> {
        for turn in 0..tries {
            if turn > 0 {
                thread::sleep(every);
            }
            let taken = self.read()?;
            if done(&taken) {
                return Ok(Some(taken));
            }
        }
        Ok(None)
    }

    /// Two readings [`IDLE_APART`] apart that both say Claude waits for a message, with the same
    /// `sig` (D-56); gives the second one. Nothing changes a state on one look alone.
    ///
    /// # Errors
    ///
    /// As [`read`](Self::read).
    fn read_idle(&self) -> Result<Option<Taken>, Refused> {
        let last = Cell::new(None);
        self.read_until(2, IDLE_APART, |on| {
            let idle = on.idle().then(|| on.sig.clone());
            let before = last.replace(idle.clone());
            idle.is_some() && before == idle
        })
    }

    /// Sends `stroke`, which `on` was read for, when the gate finds nothing against it.
    ///
    /// # Errors
    ///
    /// [`Refused`]; then nothing was sent.
    fn send(&self, on: Taken, stroke: Stroke<'_>) -> Result<(), Refused>;
}

impl Hands for Held<'_> {
    fn read(&self) -> Result<Taken, Refused> {
        self.writer.take()
    }

    fn send(&self, on: Taken, stroke: Stroke<'_>) -> Result<(), Refused> {
        self.writer.pass(self.hand(), Some(&on), stroke)
    }
}

impl Hands for Interrupt<'_> {
    fn read(&self) -> Result<Taken, Refused> {
        self.writer.take()
    }

    fn send(&self, on: Taken, stroke: Stroke<'_>) -> Result<(), Refused> {
        self.writer.pass(Hand::Interrupt, Some(&on), stroke)
    }
}

impl Interrupt<'_> {
    /// The time on the writer's clock.
    pub(crate) fn now(&self) -> Instant {
        self.writer.clock.now()
    }

    /// Sends the Escape that ends the running turn, which `on` shows. Unlike an Escape through
    /// [`send`](Hands::send), it goes out only while the newest reading shows a turn too.
    ///
    /// # Errors
    ///
    /// [`Refused`]; then nothing was sent. `screen-changed` also when the turn is over, and when
    /// at `until` output still arrives that no reading shows.
    #[expect(clippy::needless_pass_by_value, reason = "a reading is for one stroke")]
    pub(crate) fn end_turn(&self, on: Taken, until: Instant) -> Result<(), Refused> {
        let escape = Stroke::Key(NamedKey::Escape);
        self.writer.pass(Hand::Turn { until }, Some(&on), escape)
    }

    /// How many Escapes this interrupt has sent.
    fn escapes(&self) -> u64 {
        self.writer.interrupts() - self.before
    }
}

impl Held<'_> {
    /// Sends a person's own key, with no reading.
    ///
    /// # Errors
    ///
    /// [`Refused`]; then nothing was sent.
    pub(crate) fn send_own(&self, stroke: OwnStroke<'_>) -> Result<(), Refused> {
        self.writer.pass(self.hand(), None, stroke.0)
    }

    /// Types on after `interrupt`, which the holder of this lock sent itself: End interrupts the
    /// turn and then types. For that use only; without it an interrupt ends the holder's typing.
    ///
    /// It takes over the Escapes of `interrupt` alone. After an interrupt of someone else since
    /// the lock was taken, or with an `interrupt` of another writer, it changes nothing, and the
    /// holder stays refused.
    pub(crate) fn type_on_after(&mut self, interrupt: &Interrupt<'_>) {
        let ours = ptr::eq(self.writer, interrupt.writer);
        // Fewer than before it: the holder does not know of someone else's.
        if ours && self.interrupts >= interrupt.before {
            self.interrupts = interrupt.before + interrupt.escapes();
        }
    }

    const fn hand(&self) -> Hand {
        Hand::Held {
            interrupts: self.interrupts,
        }
    }
}
