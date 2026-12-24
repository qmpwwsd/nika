//! What the viewers of a terminal share with its threads: their queues, under the `screen` lock,
//! and their claims of the size, under the `program` lock.
//!
//! A claim, a leaving claimant and a `session.resize` each change the claims and the wanted size
//! in one hold of `program`, so the wanted size is always that of the newest claim that is there.
//! The program and the model read it anew when they apply it, so they end at it in whatever order
//! the callers meet.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::state::{Model, Screen, locked};
use super::{Terminal, work};
use crate::features::sessions::app::viewers::{
    CHUNK_MAX, ClaimError, EndReason, Next, QUEUE_MAX, VIEWERS_MAX, WatchError,
};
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
    /// The whole output of one filter call each.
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
    fn add(&mut self, view: View) -> Option<u64> {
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

    fn remove(&mut self, id: u64) {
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
            } else {
                queue.held += item.len();
                queue.items.push_back(item.clone());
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

/// Who claims a size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Claimant {
    Attach(u64),
    /// All app views and `session.resize`.
    App,
}

/// The claims of the size.
#[derive(Default)]
pub(super) struct Claims {
    /// Every open view with the size it gave last.
    views: Vec<(u64, View, TermSize)>,
    /// One claim per claimant, the newest last.
    newest: Vec<(Claimant, TermSize)>,
}

impl Claims {
    fn claim(&mut self, claimant: Claimant, size: TermSize) {
        self.newest.retain(|&(other, _)| other != claimant);
        self.newest.push((claimant, size));
    }

    /// Claims `size` for the view `id`, or the size it gave last.
    fn claim_view(&mut self, id: u64, size: Option<TermSize>) {
        let Some((_, view, last)) = self.views.iter_mut().find(|(other, ..)| *other == id) else {
            return;
        };
        *last = size.unwrap_or(*last);
        let (view, size) = (*view, *last);
        let claimant = match view {
            View::Attach => Claimant::Attach(id),
            View::App => Claimant::App,
        };
        self.claim(claimant, size);
    }

    /// The claim of `session.resize`. Every app view takes it as the size it gave last, or typing
    /// in one would claim its older size again.
    fn claim_app(&mut self, size: TermSize) {
        for (_, view, last) in &mut self.views {
            if *view == View::App {
                *last = size;
            }
        }
        self.claim(Claimant::App, size);
    }

    fn has_app_view(&self) -> bool {
        self.views.iter().any(|&(_, view, _)| view == View::App)
    }

    fn leave(&mut self, id: u64) {
        self.views.retain(|&(other, ..)| other != id);
        let app = self.has_app_view();
        self.newest.retain(|&(claimant, _)| match claimant {
            Claimant::Attach(other) => other != id,
            Claimant::App => app,
        });
    }
}

impl Terminal {
    /// Files a viewer of `view` and claims `size` for it.
    pub(in crate::features::sessions::app) fn join(
        &self,
        view: View,
        size: TermSize,
    ) -> Result<u64, WatchError> {
        let id = {
            let mut screen = self.shared.screen();
            if self.shared.look(&mut screen) {
                return Err(WatchError::Unavailable);
            }
            if screen.ended {
                return Err(WatchError::Ended);
            }
            screen.views.add(view).ok_or(WatchError::Full)?
        };
        self.claimed(|claims| {
            claims.views.push((id, view, size));
            claims.claim_view(id, None);
        });
        Ok(id)
    }

    /// Takes the viewer `id` out, and its claim with it.
    pub(in crate::features::sessions::app) fn leave(&self, id: u64) {
        self.shared.screen().views.remove(id);
        self.claimed(|claims| claims.leave(id));
    }

    /// Claims `size` for the viewer `id`, or the size it gave last.
    pub(in crate::features::sessions::app) fn claim_for(&self, id: u64, size: Option<TermSize>) {
        self.claimed(|claims| claims.claim_view(id, size));
    }

    /// The claim of `session.resize`, which the app views share.
    ///
    /// # Errors
    ///
    /// [`ClaimError`]: the screen is unavailable, the terminal has ended or no app view is open.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T10 `session.resize` claims")
    )]
    pub(crate) fn claim_app(&self, size: TermSize) -> Result<(), ClaimError> {
        {
            let mut screen = self.shared.screen();
            if self.shared.look(&mut screen) {
                return Err(ClaimError::Unavailable);
            }
            if screen.ended {
                return Err(ClaimError::Ended);
            }
        }
        self.claimed(|claims| {
            if !claims.has_app_view() {
                return Err(ClaimError::NoView);
            }
            claims.claim_app(size);
            Ok(())
        })
    }

    /// The size the program and the model shall have.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.2 T10 tells a client the size")
    )]
    pub(crate) fn size(&self) -> TermSize {
        locked(&self.shared.program).wanted
    }

    /// The viewers of [`View::Attach`].
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "E4.3 T3 counts the badge with it")
    )]
    pub(crate) fn attached(&self) -> u32 {
        let program = locked(&self.shared.program);
        let views = program.claims.views.iter();
        let count = views.filter(|&&(_, view, _)| view == View::Attach).count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// Changes the claims, takes the size of the newest and gives it to whoever has another.
    fn claimed<R>(&self, change: impl FnOnce(&mut Claims) -> R) -> R {
        let (result, before, wanted) = {
            let mut program = locked(&self.shared.program);
            let before = program.wanted;
            let result = change(&mut program.claims);
            if let Some(&(_, size)) = program.claims.newest.last() {
                program.wanted = size;
            }
            (result, before, program.wanted)
        };
        self.sized(before, wanted);
        result
    }

    /// Tells the model and the program that `wanted` follows `before`. Each leaves an equal size
    /// alone.
    pub(super) fn sized(&self, before: TermSize, wanted: TermSize) {
        {
            let mut screen = self.shared.screen();
            // Also when nothing changed: another claim may have set the same size and not come
            // here yet.
            screen.resize_due = true;
            // No viewer takes output of the old size once this call has returned.
            if before != wanted || screen.model_size != Some(wanted) {
                screen.views.repaint_all();
            }
        }
        self.shared.screen_changed.notify_all();
        self.shared.apply_size();
    }

    /// What [`Viewer::next`](crate::features::sessions::app::viewers::Viewer::next) gives.
    pub(in crate::features::sessions::app) fn next_for(&self, id: u64, wait: Duration) -> Next {
        let shared = &*self.shared;
        let asked = Instant::now();
        let mut screen = shared.screen();
        let mut waiting = false;
        let next = loop {
            if shared.look(&mut screen) {
                break Next::End(EndReason::Unavailable);
            }
            if screen.views.queue(id).is_some_and(|queue| queue.done) {
                break Next::End(EndReason::Exited);
            }
            let home = matches!(screen.model, Model::Home(_));
            if home && screen.resize_due {
                screen = work::resize_model(shared, screen);
                continue;
            }
            let Some(queue) = screen.views.queue(id) else {
                break Next::End(EndReason::Unavailable);
            };
            let (behind, view) = (queue.repaint_due, queue.view);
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
        (screen, repaint)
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
