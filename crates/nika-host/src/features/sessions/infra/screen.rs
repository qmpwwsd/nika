//! [`VtScreen`]: the [`ScreenModel`] over `nika-screen`. The attach filter sees the program's bytes
//! first; its output is what the screen is drawn from and what the app filter filters again, so
//! both views are of the same screen (D-40b).

use nika_screen::screen::Size;
use nika_screen::{Filter, Profile, Term};

use crate::features::sessions::domain::reading::Reading;
use crate::features::sessions::domain::terminal::{Output, ScreenModel, Screens, TermSize, View};

mod reading;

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

    fn reading(&self) -> Reading {
        reading::read(&self.term)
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
    use fake_claude::machine::{Machine, ModeLine, Scene, Setup, Vim};
    use nika_screen::draft::{DraftText, draft};
    use nika_screen::mode::{Footer, Mode, VimMark, footer, vim_mark};
    use nika_screen::prompt::permission_prompt;
    use nika_screen::screen::Size;
    use nika_screen::turn::turn_running;
    use nika_screen::{Filter, Profile, Term};

    use super::{VtScreen, VtScreens};
    use crate::features::sessions::domain::reading::Ask;
    use crate::features::sessions::domain::terminal::{ScreenModel, Screens};

    pub(super) const QUESTION: &str = "Do you want to proceed?";

    /// One state of the machine that the readers must give back.
    #[derive(Clone, Copy, Debug)]
    pub(super) struct State {
        pub(super) mode: ModeLine,
        pub(super) vim: Vim,
        pub(super) busy: bool,
        pub(super) draft: &'static str,
        pub(super) asks: bool,
    }

    pub(super) fn states() -> Vec<State> {
        use ModeLine::{AcceptEdits, Auto, Bypass, Manual, Plan, Unreadable};
        let mut states = Vec::new();
        for mode in [Manual, AcceptEdits, Plan, Auto, Bypass, Unreadable] {
            for vim in [Vim::Off, Vim::Insert, Vim::Normal] {
                for (busy, draft) in [(false, ""), (false, "abc"), (true, ""), (true, "abc")] {
                    states.extend([false, true].map(|asks| State {
                        mode,
                        vim,
                        busy,
                        draft,
                        asks,
                    }));
                }
            }
        }
        states
    }

    /// The screen of a `VtScreen` that was fed the machine's first drawing.
    fn shown(state: State) -> VtScreen {
        let scene = if state.asks {
            Scene::Prompt {
                question: QUESTION.to_owned(),
                options: vec!["Yes".to_owned(), "No".to_owned()],
            }
        } else {
            Scene::None
        };
        drawn_by(Setup {
            mode: state.mode,
            vim: state.vim,
            busy: state.busy,
            draft: state.draft.to_owned(),
            scene,
            ..Setup::default()
        })
    }

    /// The footer the readers must see. A prompt replaces the mode line.
    pub(super) fn expected_footer(state: State) -> Footer {
        let mode = match state.mode {
            _ if state.asks => return Footer::Unknown,
            ModeLine::Manual => Mode::Manual,
            ModeLine::AcceptEdits => Mode::AcceptEdits,
            ModeLine::Plan => Mode::Plan,
            ModeLine::Auto => Mode::Auto,
            ModeLine::Bypass => Mode::BypassPermissions,
            ModeLine::Unreadable => return Footer::Unknown,
        };
        Footer::Mode(mode)
    }

    /// Whether a turn shows: by the footer's hint, which needs an empty box outside vim insert
    /// mode, or by the spinner, which is read only above a box with a mode line.
    pub(super) fn expected_turn(state: State) -> bool {
        let hinted = state.draft.is_empty() && state.vim != Vim::Insert;
        state.busy && !state.asks && (hinted || state.mode != ModeLine::Unreadable)
    }

    pub(super) fn drawn_by(setup: Setup) -> VtScreen {
        let mut screen = VtScreen {
            attach: Filter::new(Profile::Attach),
            app: Filter::new(Profile::App),
            term: Term::new(Size::DEFAULT),
        };
        screen.feed(&Machine::new(setup, Vec::new()).draw());
        screen
    }

    #[test]
    fn pos_the_readers_of_nika_screen_tell_a_ghost_the_main_screen_and_other_rows() {
        let vt = drawn_by(Setup {
            draft: "abc".to_owned(),
            ghost: Some(" more".to_owned()),
            ..Setup::default()
        });
        let read = draft(&vt.term.screen()).map(|d| (d.text, d.ghost));
        assert_eq!(read, Some((DraftText::Text("abc".to_owned()), true)));

        let vt = drawn_by(Setup {
            alt: false,
            ..Setup::default()
        });
        assert!(!vt.term.screen().alt);

        let vt = drawn_by(Setup {
            scene: Scene::Rows {
                above: vec!["a row above".to_owned()],
                footer: vec!["  \u{23f8} plan mode on".to_owned()],
            },
            ..Setup::default()
        });
        let screen = vt.term.screen();
        assert!(screen.texts().iter().any(|row| row == "a row above"));
        assert_eq!(footer(&screen), Footer::Mode(Mode::Plan));
        let read = draft(&screen).map(|d| d.text);
        assert_eq!(read, Some(DraftText::Empty));
    }

    #[test]
    fn pos_the_readers_of_nika_screen_read_every_state_of_the_machine() {
        let setup = Setup::default();
        assert_eq!(
            (setup.cols, setup.rows),
            (Size::DEFAULT.cols(), Size::DEFAULT.rows())
        );
        for state in states() {
            let vt = shown(state);
            let screen = vt.term.screen();
            assert!(screen.alt && vt.term.bracketed_paste(), "{state:?}");
            assert_eq!(footer(&screen), expected_footer(state), "{state:?}");
            let mark = (state.vim == Vim::Insert && !state.asks).then_some(VimMark::Insert);
            assert_eq!(vim_mark(&screen), mark, "{state:?}");
            assert_eq!(turn_running(&screen), expected_turn(state), "{state:?}");
            let text = match state.draft {
                "" => DraftText::Empty,
                typed => DraftText::Text(typed.to_owned()),
            };
            let boxed = !state.asks && state.mode != ModeLine::Unreadable;
            // In vim normal mode the cursor stands on the last character, not after it.
            let at_end = state.vim != Vim::Normal || state.draft.is_empty();
            let read = draft(&screen).map(|draft| (draft.text, draft.cursor_at_end));
            assert_eq!(read, boxed.then_some((text, at_end)), "{state:?}");
            let prompt = permission_prompt(&screen).map(|prompt| {
                let labels: Vec<String> = prompt.options.into_iter().map(|o| o.label).collect();
                (prompt.question, labels)
            });
            let asked = (QUESTION.to_owned(), vec!["Yes".to_owned(), "No".to_owned()]);
            assert_eq!(prompt, state.asks.then_some(asked), "{state:?}");
        }
    }

    fn needs_you(rows: &[&str]) -> bool {
        let mut screen = VtScreens.open();
        screen.feed(rows.join("\r\n").as_bytes());
        screen.reading().asks()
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
        let rows = [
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
        ];
        let mut screen = VtScreens.open();
        screen.feed(rows.join("\r\n").as_bytes());
        let read = Ask::Dialog {
            notes_open: false,
            bypass: false,
        };
        assert_eq!(screen.reading().ask, Some(read), "read, not only seen");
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
