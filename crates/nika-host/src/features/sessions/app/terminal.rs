//! [`Terminal`]: one guarded terminal per agent. Its output waits in a queue for the parser
//! thread, which feeds the screen model; typed input waits in a queue for the writer thread. Both
//! threads are in [`work`], what they share is in [`state`] and the terminals of all agents are in
//! [`table`]. The thread that keeps the pace of the sizes is with their claims in [`claims`].
//!
//! A panic in the screen model, or a model that someone finds in one call longer than the hang
//! limit, makes this terminal's screen unavailable for good; the program and every other terminal
//! go on. A healthy model that comes back late with nobody having looked is kept. Residual: a
//! looker that runs before such a late call returns still ends the screen.
//!
//! A terminal takes one [`connect`](TerminalSink::connect); what a later one brings is dropped.
//!
//! Locks: `screen`, `typed` and `program` of a terminal, and the table of [`Terminals`]. No thread
//! holds two of them at once, and none is held while the model, a [`TermInput`] or a
//! [`TermResize`] is called.
//!
//! The size has one pace, whoever claims it: at least [`Waits::size_every`] lies between two
//! changes of it. A claim that comes sooner waits, and its caller does not: one thread
//! `term-size-<id>` at most per terminal sleeps until the time has come and takes the newest
//! claim that is there then. It runs only while a claim waits, holds no lock while it sleeps, and
//! is neither the parser nor the writer, so a port call that waits in it stops neither. Residual:
//! while a resize call of the port hangs, a claim that came within the pace waits until a later
//! claim.
//!
//! The viewers ([`super::viewers`]) add no lock: their queues are in `screen` and their claims in
//! `program`. The parser never waits for a viewer: a full queue is emptied. It gives way only for
//! a call that makes a viewer's repaint or a reading of the facts, never for a queue.
//!
//! Turns with the model: a reading or a repaint that waits long enough is counted in `readers`,
//! and the parser gives way to it. Once a caller has had the model, the parser feeds it once
//! before the next caller, or callers that follow each other without a pause would fill the
//! parse queue until the screen is lost. An empty queue holds no caller back, and a parser that
//! has ended leaves an empty queue: it ends with one only after the end, and no byte is queued
//! after that.

use std::fmt;
use std::io;
use std::sync::{Arc, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use nika_kernel::ids::AgentId;

use self::state::{Shared, Typed, locked};
pub(crate) use self::table::Terminals;
use super::writer::{Gate, Permit, Stamp};
use crate::features::sessions::domain::reading::Reading;
use crate::features::sessions::domain::terminal::{
    ProgramEnd, ScreenModel, TermInput, TermIoError, TermResize, TerminalSink,
};

mod claims;
mod state;
mod table;
mod views;
mod work;

/// How long the screen waits.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Waits {
    /// Output has come to rest after this long without a byte.
    pub(crate) quiet: Duration,
    /// The longest a reading waits for rest.
    pub(crate) quiet_max: Duration,
    /// How long a model may be in one call before whoever looks ends the screen, and how long
    /// a full queue may have no room.
    pub(crate) hang: Duration,
    /// The least time from one size to the next.
    pub(crate) size_every: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self {
            quiet: Duration::from_millis(30),
            quiet_max: Duration::from_millis(300),
            hang: Duration::from_secs(2),
            size_every: Duration::from_millis(50),
        }
    }
}

/// Bytes read and not yet parsed, at most.
pub(crate) const PARSE_QUEUE_MAX: usize = 262_144;

/// Bytes typed and not yet written, at most.
pub(crate) const INPUT_QUEUE_MAX: usize = 262_144;

/// The screen is unavailable: its model panicked or hangs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unavailable;

/// Starts a thread with a name and a body, or says it cannot.
type Starter<'a> = dyn Fn(String, Box<dyn FnOnce() + Send>) -> io::Result<()> + 'a;

/// Starts the thread that keeps the pace of the sizes.
type Helper = fn(String, Box<dyn FnOnce() + Send>) -> io::Result<()>;

/// `std`'s thread builder, whose thread is left to run on its own.
fn std_thread(name: String, body: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    thread::Builder::new().name(name).spawn(body).map(drop)
}

/// One agent's terminal.
pub(crate) struct Terminal {
    shared: Arc<Shared>,
    /// Kept by the writer: what has gone through its gate.
    gate: Gate,
    /// What ends the program by force, once the adapter has said.
    program_end: OnceLock<Arc<dyn ProgramEnd>>,
}

impl Terminal {
    /// What ends the program by force, once the start road has told it.
    pub(crate) fn program_end(&self) -> Option<Arc<dyn ProgramEnd>> {
        self.program_end.get().cloned()
    }
}

impl fmt::Debug for Terminal {
    /// Lengths only: both queues hold what the user must not find in a log.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unparsed = self.shared.screen().queue.len();
        let unwritten = self.shared.typed().queue.len();
        f.debug_struct("Terminal")
            .field("unparsed", &unparsed)
            .field("unwritten", &unwritten)
            .finish_non_exhaustive()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.shared.end();
    }
}

impl Terminal {
    /// A terminal over `model`, with its parser and writer running. The caller ends it.
    ///
    /// # Errors
    ///
    /// A thread cannot be started; a thread that did start ends again.
    pub(crate) fn start(
        id: &AgentId,
        model: Box<dyn ScreenModel>,
        waits: Waits,
    ) -> io::Result<Arc<Self>> {
        Self::start_with(id, model, waits, &std_thread)
    }

    /// [`start`](Self::start) with `starter` starting the threads: a test's, which cannot, or
    /// leaves the parser out.
    pub(in crate::features::sessions::app) fn start_with(
        id: &AgentId,
        model: Box<dyn ScreenModel>,
        waits: Waits,
        starter: &Starter<'_>,
    ) -> io::Result<Arc<Self>> {
        let sizes = format!("term-size-{}", id.as_str());
        let shared = Arc::new(Shared::new(model, waits, sizes, std_thread));
        // Dropped on an error, which ends the thread that runs already.
        let terminal = Self {
            shared: Arc::clone(&shared),
            gate: Gate::default(),
            program_end: OnceLock::new(),
        };
        let parser = Arc::clone(&shared);
        starter(
            format!("term-parse-{}", id.as_str()),
            Box::new(move || work::parse(&parser)),
        )?;
        starter(
            format!("term-write-{}", id.as_str()),
            Box::new(move || work::write(&shared)),
        )?;
        Ok(Arc::new(terminal))
    }

    /// What is on the screen after everything typed so far is written to the program: once the
    /// output has rested, from the later of the last byte and the last write, and no frame is
    /// open, or after the longest wait for that. The longest wait counts from the call, or from a
    /// write that ended later. The reading is never of a size older than a `set_size` that
    /// returned before this call, nor than a claim that was applied before it. A claim the pace
    /// holds back counts from the moment it is applied.
    ///
    /// Claims without a pause do not keep it past the longest wait: after that it resizes the
    /// model once more and reads, even if a newer claim has come.
    ///
    /// Bytes written after the wait began may not be in the reading: a caller that needs them
    /// compares the writer's count it took before this call.
    ///
    /// It may call the model on the caller's thread. Cost: a model that hangs in that call keeps
    /// the caller for ever, one thread for one agent whose model hangs, and no limit ends it.
    ///
    /// # Errors
    ///
    /// [`Unavailable`] when the model panicked or hangs, or the program has not read its input
    /// within the hang limit.
    pub(crate) fn fresh(&self) -> Result<Reading, Unavailable> {
        work::fresh(&self.shared)
    }

    /// The newest reading, without waiting; `None` before the first one and when the screen is
    /// unavailable.
    pub(crate) fn last(&self) -> Option<Arc<Reading>> {
        let mut screen = self.shared.screen();
        if self.shared.look(&mut screen) {
            return None;
        }
        screen.last.clone()
    }

    /// [`last`](Self::last) and, in the same look, whether it shows all the output that has
    /// arrived: none is queued, in the model, parsed and not read or in an open frame, and no
    /// resize is due.
    pub(super) fn newest(&self) -> Option<(Arc<Reading>, bool)> {
        let mut screen = self.shared.screen();
        if self.shared.look(&mut screen) {
            return None;
        }
        let shows_all = matches!(screen.model, state::Model::Home(_))
            && screen.queue.is_empty()
            && screen.stale_since.is_none()
            && !screen.in_frame
            && !screen.resize_due;
        Some((screen.last.clone()?, shows_all))
    }

    /// Whether the screen is unavailable for good.
    #[cfg(test)]
    pub(in crate::features::sessions::app) fn is_lost(&self) -> bool {
        self.shared.look(&mut self.shared.screen())
    }

    /// Queues `bytes` for the program's input as one, at once. Only the writer can make the
    /// `permit`, so every byte passes its gate.
    ///
    /// # Errors
    ///
    /// [`TermIoError::Closed`] after the end; [`TermIoError::Full`] when there is no room now.
    pub(crate) fn type_raw(&self, _permit: &Permit, bytes: &[u8]) -> Result<(), TermIoError> {
        // Whoever looks finds a hang; typing goes on without a screen.
        self.shared.look(&mut self.shared.screen());
        let mut typed = self.shared.typed();
        if typed.ended {
            return Err(TermIoError::Closed);
        }
        if typed.queue.len().saturating_add(bytes.len()) > INPUT_QUEUE_MAX {
            return Err(TermIoError::Full);
        }
        typed.queue.extend(bytes);
        self.shared.typed_changed.notify_all();
        Ok(())
    }

    /// Stamps `stamp` once everything that is queued now has left the queue. The caller holds
    /// the gate, so the last queued byte is the one it means.
    pub(super) fn mark(&self, stamp: &Arc<Stamp>) {
        let mut typed = self.shared.typed();
        let queued = typed.queue.len();
        if queued == 0 {
            stamp.written();
        } else {
            typed.marks.push((queued, Arc::clone(stamp)));
        }
    }

    /// Waits until the input queue has room for `bytes` more, for `limit` at most. More than
    /// the whole queue never fits.
    ///
    /// # Errors
    ///
    /// [`TermIoError::Closed`] after the end; [`TermIoError::Full`] when the room did not come.
    pub(crate) fn wait_room(&self, bytes: usize, limit: Duration) -> Result<(), TermIoError> {
        let full = |typed: &mut Typed| {
            !typed.ended && typed.queue.len().saturating_add(bytes) > INPUT_QUEUE_MAX
        };
        let typed = self.shared.typed();
        if !typed.ended && bytes > INPUT_QUEUE_MAX {
            return Err(TermIoError::Full);
        }
        let changed = &self.shared.typed_changed;
        let waited = changed.wait_timeout_while(typed, limit, full);
        let (typed, waited) = waited.unwrap_or_else(PoisonError::into_inner);
        if typed.ended {
            Err(TermIoError::Closed)
        } else if waited.timed_out() {
            Err(TermIoError::Full)
        } else {
            Ok(())
        }
    }

    /// Whether the terminal has ended.
    pub(crate) fn ended(&self) -> bool {
        // One lock at a time.
        let input_ended = self.shared.typed().ended;
        input_ended || self.shared.screen().ended
    }

    /// The hang limit of this terminal's waits.
    pub(super) fn hang(&self) -> Duration {
        self.shared.waits.hang
    }

    /// The gate of the writer: every queued byte passes it.
    pub(super) const fn gate(&self) -> &Gate {
        &self.gate
    }

    /// The typed bytes that are not written yet.
    #[cfg(all(test, feature = "test-fakes"))]
    pub(crate) fn unwritten(&self) -> usize {
        self.shared.typed().queue.len()
    }

    /// Whether all output is parsed and the newest reading does not show it yet.
    #[cfg(all(test, feature = "test-fakes"))]
    pub(crate) fn is_unread(&self) -> bool {
        let screen = self.shared.screen();
        let home = matches!(screen.model, state::Model::Home(_));
        home && screen.queue.is_empty() && screen.stale_since.is_some()
    }

    /// The threads of this terminal that still run.
    #[cfg(all(test, feature = "test-fakes"))]
    pub(crate) fn threads_left(&self) -> usize {
        Arc::strong_count(&self.shared) - 1
    }

    /// Gives the program and the model `size`, when it differs from the size they have, with no
    /// claim behind it. A size the program's port refused is tried again here.
    #[cfg(test)]
    pub(crate) fn set_size(&self, size: crate::features::sessions::domain::terminal::TermSize) {
        let before = std::mem::replace(&mut locked(&self.shared.program).wanted, size);
        self.shared.sized(before, size);
    }
}

impl TerminalSink for Terminal {
    fn connect(&self, input: Box<dyn TermInput>, resize: Box<dyn TermResize>) {
        {
            let mut typed = self.shared.typed();
            if typed.ended || typed.connected {
                drop(typed);
                work::discard((input, resize));
                return;
            }
            typed.connected = true;
            typed.input = Some(input);
            self.shared.typed_changed.notify_all();
        }
        let spare = {
            let mut program = locked(&self.shared.program);
            if program.ended {
                Some(resize)
            } else {
                program.port = Some(resize);
                None
            }
        };
        work::discard(spare);
        self.shared.apply_size();
    }

    fn program(&self, end: Arc<dyn ProgramEnd>) {
        // The first one stays, as with the ports.
        let _ = self.program_end.set(end);
    }

    fn feed(&self, bytes: &[u8]) {
        work::queue_output(&self.shared, bytes);
    }

    fn end(&self) {
        self.shared.end();
    }
}

#[cfg(test)]
pub(super) mod tests;
