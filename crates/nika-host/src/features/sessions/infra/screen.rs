//! [`VtScreen`]: the [`ScreenModel`] over `nika-screen`. The attach filter sees the program's bytes
//! first; its output is what the screen is drawn from and what the app filter filters again, so
//! both views are of the same screen (D-40b).

use nika_screen::confirm::confirm_shown;
use nika_screen::dialog::dialog;
use nika_screen::prompt::permission_prompt;
use nika_screen::screen::Size;
use nika_screen::{Filter, Profile, Term};

use crate::features::sessions::domain::terminal::{
    Output, ScreenFacts, ScreenModel, Screens, TermSize, View,
};

/// One agent's screen.
pub(crate) struct VtScreen {
    attach: Filter,
    app: Filter,
    term: Term,
}

impl ScreenModel for VtScreen {
    fn feed(&mut self, bytes: &[u8]) -> Output {
        let attach = self.attach.feed(bytes);
        self.term.feed(&attach);
        let app = self.app.feed(&attach);
        Output { attach, app }
    }

    fn resize(&mut self, size: TermSize) {
        // Both types hold the same bounds: a size that is not one leaves the screen as it is.
        if let Some(size) = Size::new(size.cols(), size.rows()) {
            self.term.resize(size);
        }
    }

    fn facts(&self) -> ScreenFacts {
        let screen = self.term.screen();
        ScreenFacts {
            needs_you: confirm_shown(&screen)
                || permission_prompt(&screen).is_some()
                || dialog(&screen).is_some(),
        }
    }

    fn repaint(&self, view: View) -> Vec<u8> {
        let profile = match view {
            View::Attach => Profile::Attach,
            View::App => Profile::App,
        };
        self.term.repaint(profile, self.attach.focus_reports())
    }

    fn in_frame(&self) -> bool {
        self.attach.in_frame()
    }
}

/// Makes a [`VtScreen`] of the default size for each agent.
pub(crate) struct VtScreens;

impl Screens for VtScreens {
    fn open(&self) -> Box<dyn ScreenModel> {
        Box::new(VtScreen {
            attach: Filter::new(Profile::Attach),
            app: Filter::new(Profile::App),
            term: Term::new(Size::DEFAULT),
        })
    }
}
