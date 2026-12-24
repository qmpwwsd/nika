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

#[cfg(test)]
mod tests {
    use super::VtScreens;
    use crate::features::sessions::domain::terminal::Screens;

    fn needs_you(rows: &[&str]) -> bool {
        let mut screen = VtScreens.open();
        screen.feed(rows.join("\r\n").as_bytes());
        screen.facts().needs_you
    }

    /// As wide as the screen a new agent has.
    fn rule() -> String {
        "\u{2500}".repeat(120)
    }

    #[test]
    fn pos_a_permission_prompt_needs_the_user() {
        assert!(needs_you(&[
            "Edit file notes.txt",
            " Do you want to proceed?",
            " \u{276f} 1. Yes",
            "   2. No",
            " Esc to cancel",
        ]));
    }

    #[test]
    fn pos_a_question_dialog_needs_the_user() {
        // The current tab is told by its colours alone.
        let tab = "\x1b[38;5;16;48;5;153m \u{2610} Color \x1b[0m";
        let rule = rule();
        assert!(needs_you(&[
            &rule,
            tab,
            "",
            "Which color?",
            "",
            "\u{276f} 1. Red",
            "  2. Blue",
            "  3. Type something.",
            &rule,
            "  4. Chat about this",
            "",
            "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel",
        ]));
    }

    #[test]
    fn pos_the_imports_dialog_needs_the_user() {
        assert!(needs_you(&[
            &rule(),
            "  Allow external CLAUDE.md file imports?",
            "  External imports:",
            "    /work/shared/rules/one.md",
            "  \u{276f} No, disable external imports",
            "    Yes, allow external imports",
            "  enter to confirm \u{b7} esc to disable",
        ]));
    }

    #[test]
    fn neg_an_input_box_needs_nobody() {
        let rule = rule();
        assert!(!needs_you(&[
            &rule,
            "\u{276f}\u{a0}",
            &rule,
            "  ? for shortcuts"
        ]));
    }
}
