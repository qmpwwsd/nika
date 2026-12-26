//! The looks at the screen: the reading a stroke rests on, and whether it still holds when the
//! stroke is at the gate.

use std::sync::{Arc, Weak};
use std::time::Instant;

use nika_kernel::error::ConflictReason;

use super::{GuardedWriter, Hand, READING_AGE, Seen, Taken, why};
use crate::features::sessions::domain::press::{NamedKey, Stroke, needs_reading};
use crate::features::sessions::domain::refused::Refused;

impl GuardedWriter {
    /// Reads the screen, with the stamp taken BEFORE: a write after it may not be on the screen.
    pub(super) fn take(&self) -> Result<Taken, Refused> {
        self.alive()?;
        let stamp = self.terminal.gate().seen().seq;
        #[cfg(test)]
        self.hooks.fire_stamped();
        let reading = self.terminal.fresh();
        // An agent that ended meanwhile says so, whatever its screen did.
        self.alive()?;
        let reading = reading.map_err(|_| Refused::Unavailable)?;
        #[cfg(test)]
        self.hooks.fire_taken();
        if reading.vim.is_some() {
            self.learned(super::Editor::Vim);
        }
        Ok(Taken {
            reading,
            stamp,
            at: self.clock.now(),
            from: Arc::downgrade(&self.terminal),
        })
    }

    /// Whether the screen is still the one `on` was read from. `false`: `stroke` could answer
    /// something, or decline it as an Escape does, and output has arrived that no reading shows
    /// yet.
    pub(super) fn unchanged(
        &self,
        seen: &Seen,
        hand: Hand,
        on: &Taken,
        stroke: Stroke<'_>,
        now: Instant,
    ) -> Result<bool, Refused> {
        let changed = why(ConflictReason::ScreenChanged);
        let ours = Weak::as_ptr(&on.from) == Arc::as_ptr(&self.terminal);
        let old = now.saturating_duration_since(on.at) > READING_AGE;
        if !ours || on.stamp != seen.seq || old {
            return Err(changed);
        }
        let (last, shows_all) = self.terminal.newest().ok_or(Refused::Unavailable)?;
        // `sig` leaves out the paste mode, and without it the marks of a paste are not read.
        let paste_lost = matches!(stroke, Stroke::Paste(_)) && !last.paste_mode;
        // Nor does it say whether a turn runs, and what ends a turn needs one.
        let turn_over = matches!(hand, Hand::Turn { .. }) && !last.busy;
        if last.sig != on.sig || paste_lost || turn_over {
            return Err(changed);
        }
        let escape = matches!(stroke, Stroke::Key(NamedKey::Escape));
        Ok(shows_all || !(escape || needs_reading(&stroke)))
    }

    /// Reads, outside the gate, what has arrived. The stroke still rests on the caller's reading:
    /// the gate compares that one with this newer one.
    pub(super) fn catch_up(&self) -> Result<(), Refused> {
        let read = self.terminal.fresh();
        self.alive()?;
        read.map(drop).map_err(|_| Refused::Unavailable)
    }
}
