//! The hands that send: the holder of the lock and the interrupt, what they read and what goes
//! out with no reading. Each of their sends ends in the writer's gate.

use std::ops::Deref;
use std::sync::Weak;
use std::thread;
use std::time::{Duration, Instant};

use super::lock::{Lock, Slot};
use super::{GuardedWriter, Hand, Terminal};
use crate::features::sessions::domain::press::{Stroke, needs_reading};
use crate::features::sessions::domain::reading::Reading;
use crate::features::sessions::domain::refused::Refused;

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

/// The one lock of a writer, until it drops.
pub(crate) struct Held<'a> {
    pub(super) writer: &'a GuardedWriter,
    pub(super) _lock: Lock<'a>,
}

/// The interrupt slot of a writer, until it drops: it needs no lock.
pub(crate) struct Interrupt<'a> {
    pub(super) writer: &'a GuardedWriter,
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
        self.writer.pass(Hand::Held, Some(&on), stroke)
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

impl Held<'_> {
    /// Sends a person's own key, with no reading.
    ///
    /// # Errors
    ///
    /// [`Refused`]; then nothing was sent.
    pub(crate) fn send_own(&self, stroke: OwnStroke<'_>) -> Result<(), Refused> {
        self.writer.pass(Hand::Own, None, stroke.0)
    }
}
