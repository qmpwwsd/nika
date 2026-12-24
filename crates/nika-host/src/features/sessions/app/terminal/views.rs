//! What the viewers of a terminal share with its threads: their queues, under the `screen` lock.
//! Their claims of the size are in [`claims`](super::claims).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::state::{Model, Screen, Turn};
use super::{Terminal, work};
use crate::features::sessions::app::viewers::{CHUNK_MAX, EndReason, Next, QUEUE_MAX, VIEWERS_MAX};
use crate::features::sessions::domain::terminal::{Output, TermSize, View};

/// The queues of the viewers.
#[derive(Default)]
pub(super) struct Views {
    queues: Vec<Queue>,
    last_id: u64,
}

/// What one viewer has not taken yet.
struct Queue {
    id: u64,
    view: View,
    /// The whole output of one or more filter calls each, [`CHUNK_MAX`] bytes at most unless one
    /// call gave more.
    items: VecDeque<Vec<u8>>,
    /// The bytes of `items`.
    held: usize,
    /// It gets a repaint next, and takes no output before that.
    repaint_due: bool,
    /// It was told that the program has exited, which stays so.
    done: bool,
}

impl Queue {
    fn empty(&mut self) {
        self.items = VecDeque::new();
        self.held = 0;
    }
}

impl Views {
    /// A queue for one viewer more; `None` when there are [`VIEWERS_MAX`].
    pub(super) fn add(&mut self, view: View) -> Option<u64> {
        if self.queues.len() >= VIEWERS_MAX {
            return None;
        }
        self.last_id += 1;
        self.queues.push(Queue {
            id: self.last_id,
            view,
            items: VecDeque::new(),
            held: 0,
            repaint_due: true,
            done: false,
        });
        Some(self.last_id)
    }

    pub(super) fn remove(&mut self, id: u64) {
        self.queues.retain(|queue| queue.id != id);
    }

    fn queue(&mut self, id: u64) -> Option<&mut Queue> {
        self.queues.iter_mut().find(|queue| queue.id == id)
    }

    /// Queues the output of one filter call. A queue with no room for it is emptied.
    pub(super) fn give(&mut self, output: &Output) {
        for queue in &mut self.queues {
            let item = match queue.view {
                View::Attach => &output.attach,
                View::App => &output.app,
            };
            if queue.repaint_due || item.is_empty() {
                continue;
            }
            if queue.held.saturating_add(item.len()) > QUEUE_MAX {
                queue.empty();
                queue.repaint_due = true;
                continue;
            }
            queue.held += item.len();
            // Small outputs share an item: without that the bound would count bytes and not
            // what they are kept in.
            match queue.items.back_mut() {
                Some(last) if last.len().saturating_add(item.len()) <= CHUNK_MAX => {
                    last.extend_from_slice(item);
                }
                _ => queue.items.push_back(item.clone()),
            }
        }
    }

    /// Every viewer repaints next: the size has changed.
    pub(super) fn repaint_all(&mut self) {
        for queue in &mut self.queues {
            queue.empty();
            queue.repaint_due = true;
        }
    }

    /// Lets go of all queued output.
    pub(super) fn empty(&mut self) {
        self.queues.iter_mut().for_each(Queue::empty);
    }

    /// Whole items from the front, [`CHUNK_MAX`] bytes together at most; `None` when none waits.
    fn take(&mut self, id: u64) -> Option<Vec<u8>> {
        let queue = self.queue(id)?;
        let mut out = queue.items.pop_front()?;
        while let Some(next) = queue.items.front() {
            if out.len().saturating_add(next.len()) > CHUNK_MAX {
                break;
            }
            out.extend_from_slice(next);
            queue.items.pop_front();
        }
        queue.held = queue.held.saturating_sub(out.len());
        Some(out)
    }
}

impl Terminal {
    /// What [`Viewer::next`](crate::features::sessions::app::viewers::Viewer::next) gives.
    pub(in crate::features::sessions::app) fn next_for(&self, id: u64, wait: Duration) -> Next {
        let shared = &*self.shared;
        let asked = Instant::now();
        let mut screen = shared.screen();
        let mut waiting = false;
        let next = loop {
            // Before the look: a screen that breaks later takes no end back.
            if screen.views.queue(id).is_some_and(|queue| queue.done) {
                break Next::End(EndReason::Exited);
            }
            if shared.look(&mut screen) {
                break Next::End(EndReason::Unavailable);
            }
            let home = matches!(screen.model, Model::Home(_)) && !screen.parser_first();
            if home && screen.resize_due {
                screen = work::resize_model(shared, screen);
                screen.turn = Turn::Parser;
                continue;
            }
            let Some(queue) = screen.views.queue(id) else {
                break Next::End(EndReason::Unavailable);
            };
            let (behind, view) = (queue.repaint_due, queue.view);
            // Another thread of this viewer has taken the repaint.
            if !behind && std::mem::take(&mut waiting) {
                screen.readers -= 1;
                shared.screen_changed.notify_all();
            }
            if behind && home {
                let (back, repaint) = self.paint(screen, id, view);
                screen = back;
                match repaint {
                    Some(repaint) => break repaint,
                    None => continue,
                }
            }
            if !behind {
                if let Some(out) = screen.views.take(id) {
                    break Next::Out(out);
                }
                if screen.ended && screen.queue.is_empty() && home {
                    if let Some(queue) = screen.views.queue(id) {
                        queue.done = true;
                    }
                    break Next::End(EndReason::Exited);
                }
            }
            let left = wait.saturating_sub(asked.elapsed());
            if left.is_zero() {
                break Next::Idle;
            }
            if behind && !waiting {
                // The parser gives way for one call, or output that never rests would keep the
                // model from us.
                waiting = true;
                screen.readers += 1;
            }
            screen = shared.screen_wait(screen, left.min(shared.waits.hang));
        };
        if waiting {
            screen.readers -= 1;
            shared.screen_changed.notify_all();
        }
        next
    }

    /// The repaint of the viewer `id`; `None` when the model did not give it. Its queue is empty
    /// and takes output again in the same hold of the lock that has the model back, so no output
    /// is lost between.
    fn paint<'a>(
        &'a self,
        screen: std::sync::MutexGuard<'a, Screen>,
        id: u64,
        view: View,
    ) -> (std::sync::MutexGuard<'a, Screen>, Option<Next>) {
        let (mut screen, bytes) = work::lend(&self.shared, screen, |model| model.repaint(view));
        let size = screen.model_size.unwrap_or(TermSize::DEFAULT);
        let repaint = bytes.map(|bytes| {
            if let Some(queue) = screen.views.queue(id) {
                queue.empty();
                queue.repaint_due = false;
            }
            Next::Repaint { size, bytes }
        });
        screen.turn = Turn::Parser;
        (screen, repaint)
    }
}

#[cfg(test)]
impl Views {
    /// Lets every queue hold output, as after its repaint.
    pub(super) fn caught_up(&mut self) {
        self.queues
            .iter_mut()
            .for_each(|queue| queue.repaint_due = false);
    }

    /// The items queued for each viewer.
    pub(super) fn items(&self) -> Vec<usize> {
        self.queues.iter().map(|queue| queue.items.len()).collect()
    }
}

#[cfg(test)]
impl Terminal {
    /// The bytes queued for each viewer.
    pub(in crate::features::sessions::app) fn held(&self) -> Vec<usize> {
        let screen = self.shared.screen();
        screen.views.queues.iter().map(|queue| queue.held).collect()
    }

    /// Whether no output waits for the model and none is in a call.
    pub(in crate::features::sessions::app) fn is_parsed(&self) -> bool {
        let screen = self.shared.screen();
        screen.queue.is_empty() && matches!(screen.model, Model::Home(_))
    }

    /// Who waits to be next with the model.
    pub(in crate::features::sessions::app) fn readers(&self) -> u32 {
        self.shared.screen().readers
    }
}
