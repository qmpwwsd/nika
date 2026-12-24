//! The survey rows and the scroll pill.

mod pill;
mod survey;

/// The pill and the post-rating row, for the hostile corpus.
pub(crate) fn corpus_screens() -> Vec<crate::screen::Screen> {
    let mut screens = pill::corpus_screens();
    screens.push(survey::corpus_screen());
    screens
}
