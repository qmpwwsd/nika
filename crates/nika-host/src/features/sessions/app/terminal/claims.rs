//! The claims of the size, under the `program` lock, and the calls of a terminal that change them.
//!
//! A claim, a leaving claimant and a `session.resize` each change the claims and the wanted size
//! in one hold of `program`, so the wanted size is always that of the newest claim that is there.
//! The program and the model read it anew when they apply it, so they end at it in whatever order
//! the callers meet.

use super::Terminal;
use super::state::locked;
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
}
