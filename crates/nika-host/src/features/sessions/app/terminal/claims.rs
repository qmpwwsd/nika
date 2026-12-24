//! The claims of the size, under the `program` lock, and the calls of a terminal that change them.
//!
//! A claim, a leaving claimant and a `session.resize` each change the claims in one hold of
//! `program`. In the same hold the wanted size takes that of the newest claim that is there, if the
//! pace allows it; else the thread that keeps the pace takes it when the time has come. The program
//! and the model read the wanted size anew when they apply it, so they end at it in whatever order
//! the callers meet.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::Terminal;
use super::state::{Program, Shared, locked};
use crate::features::sessions::app::viewers::{ClaimError, WatchError};
use crate::features::sessions::domain::terminal::{TermSize, View};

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

/// What a change of the claims leaves to do.
enum Follow {
    /// The wanted size is that of the newest claim: it follows `before`.
    Now { before: TermSize, wanted: TermSize },
    /// The pace holds the newest claim back: the thread that keeps it has to be started.
    Start,
    /// The pace holds it back, and that thread runs.
    Held,
}

impl Program {
    /// The size of the newest claim, when the wanted size is another.
    fn waiting(&self) -> Option<TermSize> {
        let &(_, size) = self.claims.newest.last()?;
        (size != self.wanted).then_some(size)
    }

    /// Makes `size` the wanted one, and gives the one before.
    fn change_to(&mut self, size: TermSize) -> TermSize {
        self.changed_at = Some(Instant::now());
        std::mem::replace(&mut self.wanted, size)
    }

    /// How long the pace holds the next change back.
    fn held_for(&self, every: Duration) -> Duration {
        self.changed_at
            .map_or(Duration::ZERO, |at| every.saturating_sub(at.elapsed()))
    }

    /// Takes the size of the newest claim, unless the pace holds it back. An ended terminal has
    /// no pace: nothing of it reaches the program.
    fn follow(&mut self, every: Duration) -> Follow {
        let mut before = self.wanted;
        if let Some(size) = self.waiting() {
            if !self.ended && !self.held_for(every).is_zero() {
                if std::mem::replace(&mut self.pacing, true) {
                    return Follow::Held;
                }
                return Follow::Start;
            }
            before = self.change_to(size);
        }
        Follow::Now {
            before,
            wanted: self.wanted,
        }
    }
}

impl Shared {
    /// Tells the model and the program that `wanted` follows `before`. Each leaves an equal size
    /// alone.
    pub(super) fn sized(&self, before: TermSize, wanted: TermSize) {
        {
            let mut screen = self.screen();
            // Also when nothing changed: another claim may have set the same size and not come
            // here yet.
            screen.resize_due = true;
            // No viewer takes output of the old size once this call has returned.
            if before != wanted || screen.model_size != Some(wanted) {
                screen.views.repaint_all();
            }
        }
        self.screen_changed.notify_all();
        self.apply_size();
    }

    /// Starts the thread that keeps the pace. When it cannot be started the newest claim is
    /// applied here and now: a size is never lost.
    fn start_pacing(self: &Arc<Self>) {
        let (name, start) = {
            let program = locked(&self.program);
            (program.helper_name.clone(), program.helper)
        };
        let shared = Arc::clone(self);
        if start(name, Box::new(move || shared.pace())).is_ok() {
            return;
        }
        let (before, wanted) = {
            let mut program = locked(&self.program);
            program.pacing = false;
            let size = program.waiting().unwrap_or(program.wanted);
            (program.change_to(size), size)
        };
        self.sized(before, wanted);
    }

    /// Applies the claims the pace held back, each time the newest one there is, until none waits
    /// or the terminal has ended. It sleeps and calls the port with no lock held.
    fn pace(&self) {
        let mut program = locked(&self.program);
        while !program.ended
            && let Some(size) = program.waiting()
        {
            let left = program.held_for(self.waits.size_every);
            if left.is_zero() {
                let before = program.change_to(size);
                drop(program);
                self.sized(before, size);
            } else {
                drop(program);
                thread::sleep(left);
            }
            program = locked(&self.program);
        }
        // In the hold of the last look: a claim that comes after it starts a new thread.
        program.pacing = false;
    }
}

#[cfg(test)]
impl Terminal {
    /// How many claims are kept.
    pub(super) fn kept_claims(&self) -> usize {
        locked(&self.shared.program).claims.newest.len()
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
    #[cfg(test)]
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

    /// Changes the claims and gives the size of the newest to whoever has another, now or at the
    /// pace. It does not wait for the pace.
    fn claimed<R>(&self, change: impl FnOnce(&mut Claims) -> R) -> R {
        let (result, follow) = {
            let mut program = locked(&self.shared.program);
            let result = change(&mut program.claims);
            (result, program.follow(self.shared.waits.size_every))
        };
        match follow {
            Follow::Now { before, wanted } => self.shared.sized(before, wanted),
            Follow::Start => self.shared.start_pacing(),
            Follow::Held => {}
        }
        result
    }
}
