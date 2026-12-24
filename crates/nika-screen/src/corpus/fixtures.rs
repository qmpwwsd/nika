//! The fixtures of the other readers' tests, as whole screens. None is copied here.

use crate::fixture::nudge::nudge;
use crate::fixture::subagents::agents;
use crate::fixture::tasks::task_screen;
use crate::fixture::{BoxFixture, TRUST, screen, screen_of};
use crate::screen::Screen;
use crate::survey::PROMPT;

/// Every fixture screen.
pub(super) fn screens() -> Vec<Screen> {
    let (boxed, cursor) = BoxFixture {
        insert: true,
        label: Some("demo".to_owned()),
        ghost: Some("run the tests in acme-api".to_owned()),
        ..BoxFixture::default()
    }
    .rows();
    let dialog: Vec<String> = PROMPT.iter().map(|&row| row.to_owned()).collect();
    let mut screens = vec![
        screen(120, boxed, Some(cursor)),
        screen_of(&nudge()),
        screen_of(&[dialog.clone(), agents(3)].concat()),
        screen_of(&task_screen(&dialog, 40, true)),
        screen_of(&TRUST),
    ];
    screens.extend(crate::dialog::corpus_screens());
    screens.extend(crate::survey::corpus_screens());
    screens.extend(crate::draft::corpus_screens());
    screens.extend(crate::turn::corpus_screens());
    screens.extend(crate::marks::corpus_screens());
    screens
}
