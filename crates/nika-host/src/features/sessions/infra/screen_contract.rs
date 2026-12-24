//! What every [`ScreenModel`] does, for the fake and the real one alike.

use crate::features::sessions::domain::terminal::{ScreenModel, TermSize, View};

/// Whether `bytes` hold `text`.
fn holds_text(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

/// Runs the contract over screens that `make` makes. A screen that breaks it panics.
pub(crate) fn holds(make: &dyn Fn() -> Box<dyn ScreenModel>) {
    plain_text_comes_out_unchanged(&mut *make());
    frames_open_and_close(&mut *make());
    a_repaint_holds_what_was_fed(&mut *make());
    a_resize_keeps_it_usable(&mut *make());
    an_empty_screen_needs_nobody(&*make());
}

fn plain_text_comes_out_unchanged(model: &mut dyn ScreenModel) {
    let output = model.feed(b"plain words");
    assert_eq!(output.attach, b"plain words");
    assert_eq!(output.app, b"plain words");
}

fn frames_open_and_close(model: &mut dyn ScreenModel) {
    assert!(!model.in_frame());
    model.feed(b"\x1b[?2026h");
    assert!(model.in_frame(), "a frame is open");
    model.feed(b"\x1b[?2026l");
    assert!(!model.in_frame(), "the frame is closed");
}

fn a_repaint_holds_what_was_fed(model: &mut dyn ScreenModel) {
    for view in [View::Attach, View::App] {
        assert!(!holds_text(&model.repaint(view), b"x"), "{view:?}");
    }
    model.feed(b"x");
    for view in [View::Attach, View::App] {
        assert!(holds_text(&model.repaint(view), b"x"), "{view:?}");
    }
}

#[expect(clippy::unwrap_used, reason = "80x24 is a valid size")]
fn a_resize_keeps_it_usable(model: &mut dyn ScreenModel) {
    model.resize(TermSize::new(80, 24).unwrap());
    assert_eq!(model.feed(b"after").attach, b"after");
    assert!(holds_text(&model.repaint(View::Attach), b"after"));
}

fn an_empty_screen_needs_nobody(model: &dyn ScreenModel) {
    assert!(!model.facts().needs_you);
}
