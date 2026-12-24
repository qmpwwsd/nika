//! The bytes that bring a viewer to the screen of the model (decision D-41).
//!
//! Not restored: a scroll region and a line-drawing charset set at that moment, because `vt100`
//! tells neither (residual RES-E4-2).

use super::Term;
use crate::filter::{Filter, Profile};

/// What `state_formatted` writes only while it is on, switched off: a viewer that lost the bytes
/// that switched it off would keep it. Synchronized update, the mouse modes and encodings, focus
/// reports, the cursor shape and both charsets.
const RESET: &[u8] = b"\x1b[?2026l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1005l\
                       \x1b[?1006l\x1b[0 q\x1b(B\x1b)B";

impl Term {
    /// The bytes after which a viewer of this size shows [`Term::screen`], whatever it showed
    /// before, as `profile` lets them through. `focus_reports` is
    /// [`Filter::focus_reports`] of the `Attach` filter that feeds this model.
    #[must_use]
    pub fn repaint(&self, profile: Profile, focus_reports: bool) -> Vec<u8> {
        let shown = self.parser.screen();
        let mut bytes = RESET.to_vec();
        let alternate: &[u8] = if shown.alternate_screen() {
            b"\x1b[?1049h"
        } else {
            b"\x1b[?1049l"
        };
        bytes.extend_from_slice(alternate);
        bytes.extend_from_slice(b"\x1b[r");
        bytes.extend_from_slice(shown.state_formatted().as_bytes());
        if focus_reports {
            bytes.extend_from_slice(b"\x1b[?1004h");
        }
        Filter::new(profile).feed(&bytes)
    }
}
