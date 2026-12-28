//! What a terminal and its threads share: the output side, the input side and the program's
//! size, each under its own lock.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::claims::Claims;
use super::views::Views;
use super::{Helper, Waits, work};
use crate::features::sessions::app::writer::Stamp;
use crate::features::sessions::domain::reading::Reading;
use crate::features::sessions::domain::terminal::{
    ScreenModel, TermInput, TermIoError, TermResize, TermSize,
};

/// Where the screen model is.
pub(super) enum Model {
    Home(Box<dyn ScreenModel>),
    /// In a call that began then.
    Out(Instant),
    /// Unavailable for good.
    Gone,
}

/// Who the model is for next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Turn {
    Anyone,
    /// A caller has had it: the parser feeds once before the next one.
    Parser,
}

/// The output side.
pub(super) struct Screen {
    pub(super) model: Model,
    /// Read and not yet parsed.
    pub(super) queue: VecDeque<u8>,
    /// The terminal has ended.
    pub(super) ended: bool,
    /// The model may not have the wanted size.
    pub(super) resize_due: bool,
    /// The size the model was given last.
    pub(super) model_size: Option<TermSize>,
    /// The viewers' queues.
    pub(super) views: Views,
    /// Readings that have waited long enough and want the model next.
    pub(super) readers: u32,
    /// Who is next with the model, see [`parser_first`](Self::parser_first).
    pub(super) turn: Turn,
    /// When the last byte came.
    pub(super) fed_at: Instant,
    /// Whether the model was in a frame after its last bytes.
    pub(super) in_frame: bool,
    /// The newest reading; `None` before the first one.
    pub(super) last: Option<Arc<Reading>>,
    /// Since when bytes were parsed that `last` does not show; `None` while it shows all.
    pub(super) stale_since: Option<Instant>,
}

impl Screen {
    /// Ends the screen for good when the model has been out for `hang`, and says whether it is
    /// unavailable.
    pub(super) fn look(&mut self, hang: Duration) -> bool {
        if matches!(self.model, Model::Out(since) if since.elapsed() >= hang) {
            self.lose();
        }
        matches!(self.model, Model::Gone)
    }

    /// Whether the parser is next with the model, before any caller. With an empty queue it has
    /// nothing to feed and holds nobody back.
    pub(super) fn parser_first(&self) -> bool {
        self.turn == Turn::Parser && !self.queue.is_empty()
    }

    /// Makes the screen unavailable. The caller wakes the waiters.
    pub(super) fn lose(&mut self) {
        self.model = Model::Gone;
        self.queue = VecDeque::new();
        self.views.empty();
    }
}

/// The input side.
pub(super) struct Typed {
    /// Typed and not yet written.
    pub(super) queue: VecDeque<u8>,
    /// The program's input, until the writer thread takes it.
    pub(super) input: Option<Box<dyn TermInput>>,
    /// Escapes whose gap waits for their write: each with the bytes of the queue up to it.
    pub(super) marks: Vec<(usize, Arc<Stamp>)>,
    /// `connect` has been taken: a later one is not.
    pub(super) connected: bool,
    pub(super) ended: bool,
    /// When the program's input last returned from a write; `None` before the first one.
    pub(super) written_at: Option<Instant>,
}

impl Typed {
    /// `done` bytes have left the front of the queue: the marks among them are stamped.
    pub(super) fn left(&mut self, done: usize) {
        self.marks.retain_mut(|(upto, stamp)| {
            let gone = *upto <= done;
            if gone {
                stamp.written();
            } else {
                *upto -= done;
            }
            !gone
        });
    }
}

/// The size the terminal shall have, and the port that gives it to the program.
pub(super) struct Program {
    pub(super) wanted: TermSize,
    /// When a claim last changed `wanted`; `None` before the first one does.
    pub(super) changed_at: Option<Instant>,
    /// The thread that keeps the pace runs, or is being started.
    pub(super) pacing: bool,
    /// The name of that thread and what starts it.
    pub(super) helper_name: String,
    pub(super) helper: Helper,
    /// Who has claimed which size.
    pub(super) claims: Claims,
    /// What the port was given last.
    applied: Option<TermSize>,
    /// `None` before `connect` and while one thread is in a call of it.
    pub(super) port: Option<Box<dyn TermResize>>,
    pub(super) ended: bool,
}

/// What the terminal and its threads share. The threads hold no
/// [`Terminal`](super::Terminal), so the last handle ends them.
pub(super) struct Shared {
    pub(super) waits: Waits,
    screen: Mutex<Screen>,
    pub(super) screen_changed: Condvar,
    typed: Mutex<Typed>,
    pub(super) typed_changed: Condvar,
    pub(super) program: Mutex<Program>,
}

impl Drop for Shared {
    /// What is still here is foreign code: the model, and an input no writer took.
    fn drop(&mut self) {
        let screen = self
            .screen
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        work::discard(std::mem::replace(&mut screen.model, Model::Gone));
        let typed = self.typed.get_mut().unwrap_or_else(PoisonError::into_inner);
        work::discard(typed.input.take());
    }
}

/// The lock of `mutex`. No call holds one while it runs foreign code, so a poisoned one is whole.
pub(super) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub(super) fn new(
        model: Box<dyn ScreenModel>,
        waits: Waits,
        helper_name: String,
        helper: Helper,
    ) -> Self {
        let now = Instant::now();
        let screen = Screen {
            model: Model::Home(model),
            queue: VecDeque::new(),
            ended: false,
            resize_due: true,
            model_size: None,
            views: Views::default(),
            readers: 0,
            turn: Turn::Anyone,
            fed_at: now,
            in_frame: false,
            last: None,
            stale_since: None,
        };
        Self {
            waits,
            screen: Mutex::new(screen),
            screen_changed: Condvar::new(),
            typed: Mutex::new(Typed {
                queue: VecDeque::new(),
                input: None,
                connected: false,
                ended: false,
                written_at: None,
                marks: Vec::new(),
            }),
            typed_changed: Condvar::new(),
            program: Mutex::new(Program {
                wanted: TermSize::DEFAULT,
                changed_at: None,
                pacing: false,
                helper_name,
                helper,
                claims: Claims::default(),
                applied: None,
                port: None,
                ended: false,
            }),
        }
    }

    pub(super) fn screen(&self) -> MutexGuard<'_, Screen> {
        locked(&self.screen)
    }

    pub(super) fn typed(&self) -> MutexGuard<'_, Typed> {
        locked(&self.typed)
    }

    /// Whether the screen is unavailable, which a hanging model becomes here.
    pub(super) fn look(&self, screen: &mut Screen) -> bool {
        let gone = screen.look(self.waits.hang);
        if gone {
            self.screen_changed.notify_all();
        }
        gone
    }

    /// Waits on the screen until it changes, for `limit` at most.
    pub(super) fn screen_wait<'a>(
        &self,
        screen: MutexGuard<'a, Screen>,
        limit: Duration,
    ) -> MutexGuard<'a, Screen> {
        let waited = self.screen_changed.wait_timeout(screen, limit);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }

    /// Marks the terminal ended and wakes everyone. It never waits for a thread or a call.
    pub(super) fn end(&self) {
        self.screen().ended = true;
        self.screen_changed.notify_all();
        self.typed().ended = true;
        self.typed_changed.notify_all();
        let port = {
            let mut program = locked(&self.program);
            program.ended = true;
            program.port.take()
        };
        work::discard(port);
    }

    /// Gives the program the wanted size, unless another thread is doing that: that one goes on
    /// until the program has the newest size. A size the port refused is not applied: the next
    /// claim tries again, the same size included.
    pub(super) fn apply_size(&self) {
        let mut program = locked(&self.program);
        let Some(mut port) = program.port.take() else {
            return;
        };
        while !program.ended && program.applied != Some(program.wanted) {
            let size = program.wanted;
            program.applied = Some(size);
            drop(program);
            let mut answer = Ok(());
            work::guarded(|| answer = port.resize(size));
            program = locked(&self.program);
            let refused = match answer {
                // A program that is gone needs no size.
                Ok(()) | Err(TermIoError::Closed) => false,
                Err(TermIoError::Full) => true,
            };
            if refused {
                program.applied = None;
                // A newer claim found no port here: it still gets its try.
                if program.wanted == size {
                    break;
                }
            }
        }
        if program.ended {
            drop(program);
            work::discard(port);
        } else {
            program.port = Some(port);
        }
    }
}
