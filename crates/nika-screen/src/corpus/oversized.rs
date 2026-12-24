//! Screens with a text over its limit that a reader cuts, so that a reader which loses the cut
//! fails the bounds. A limit that makes a reader refuse the screen has no screen here: nothing
//! would reach the bounds.

use crate::fixture::{BoxFixture, screen, screen_of};
use crate::screen::Screen;

/// A permission prompt with a long question and label, and a box with a long suggestion.
pub(super) fn screens() -> [Screen; 2] {
    let prompt = screen_of(&[
        &format!("{}?", "Q".repeat(250)),
        &format!("\u{276f} 1. Yes, and allow {}", "x".repeat(200)),
        "  2. No",
        "Esc to cancel \u{b7} Tab to amend",
    ]);
    let (boxed, cursor) = BoxFixture {
        cols: 400,
        ghost: Some("z".repeat(300)),
        ..BoxFixture::default()
    }
    .rows();
    [prompt, screen(400, boxed, Some(cursor))]
}
