//! The full-screen scripts: what claude's screen looks like, drawn with plain bytes to stdout.

use std::io;

use serde_json::json;

use crate::scenario::{self, Run};

/// Which full-screen script is played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tui {
    /// A transcript, the input box and the footer.
    Plain,
    /// The same, with the escape sequences that a view must not pass on.
    Escapes,
    /// The trust dialog first, with no hook; after one line the hooks of `say hello`.
    TrustFirst,
}

/// The alternate screen and bracketed paste.
const ENTER: &str = "\x1b[?1049h\x1b[?2004h";

/// Sequences between two words: an app view drops them all; an attach keeps the mouse mode `?1003h`.
const ESCAPES: &str = concat!(
    "before",
    "\x1b[?1003h",
    "\x1b]52;c;aGVsbG8=\x07",
    "\x1b]1337;SetUserVar=a=Yg==\x07",
    "\x1bPq\x1b\\",
    "\x1b_apc\x1b\\",
    "\x1b^pm\x1b\\",
    "\x1bXsos\x1b\\",
    "\x1b[c\x1b[>c\x1b[6n\x1b[21t\x1b[?2026$p\x1b[>q\x1b[?u",
    "after",
);

/// Claude's trust dialog, one row each.
const TRUST: [&str; 10] = [
    " Trust this folder?",
    "",
    " /work/demo",
    "",
    " Files here can run code without asking. Learn more",
    "",
    " \u{276f} No, exit",
    "   Yes, I trust this folder",
    "",
    " enter to confirm \u{b7} esc to cancel",
];

/// The footer under the input box.
const FOOTER: &str = "  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)";

/// The transcript rows kept, so that the box stays on the screen.
const KEPT: usize = 20;

fn rule() -> String {
    "\u{2500}".repeat(100)
}

/// The screen is cleared and these rows are drawn from its top.
fn draw_rows(rows: &[&str]) -> String {
    format!("\x1b[2J\x1b[H{}", rows.join("\r\n"))
}

/// The transcript, the input box and the footer.
fn screen(transcript: &[String]) -> String {
    let rule = rule();
    let mut rows: Vec<&str> = transcript.iter().map(String::as_str).collect();
    rows.extend([rule.as_str(), "\u{276f}\u{a0}", rule.as_str(), FOOTER]);
    draw_rows(&rows)
}

fn trust() -> String {
    let rule = rule();
    let mut rows = vec![rule.as_str()];
    rows.extend(TRUST);
    draw_rows(&rows)
}

impl Run<'_> {
    /// Plays `tui` until `/exit` or the end of the input.
    pub(crate) fn tui(&mut self, tui: Tui) -> io::Result<()> {
        self.out.draw(ENTER.as_bytes());
        if tui == Tui::TrustFirst {
            self.out.draw(trust().as_bytes());
            if self.input_line().is_none() {
                return Ok(());
            }
            self.post_all(&scenario::plan("say hello").steps)?;
        }
        let mut transcript = match tui {
            Tui::Escapes => vec![ESCAPES.to_owned()],
            Tui::Plain | Tui::TrustFirst => Vec::new(),
        };
        loop {
            self.out.draw(screen(&transcript).as_bytes());
            let Some(line) = self.input_line() else {
                return Ok(());
            };
            if line == "/exit" {
                let fields = json!({"reason": "prompt_input_exit"});
                self.post("SessionEnd", &fields)?;
                return Ok(());
            }
            transcript.push(format!("you typed: {line}"));
            if transcript.len() > KEPT {
                transcript.remove(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;

    use serde_json::{Value, json};

    use crate::hooks::Hooks;
    use crate::run_args;
    use crate::scenario::Clock;
    use crate::testing::{Lines, full};

    /// The events the hooks were posted.
    #[derive(Clone, Default)]
    struct Posted(Rc<RefCell<Vec<String>>>);

    impl Hooks for Posted {
        fn post(&mut self, event: &str, _: &Value) -> Option<Value> {
            self.0.borrow_mut().push(event.to_owned());
            Some(json!({}))
        }
    }

    struct NoWait;

    impl Clock for NoWait {
        fn wait_until(&mut self, _: u64) {}
    }

    /// Runs `brief` with `input` on stdin: the exit code, what was drawn and the hooks posted.
    fn play(brief: &str, input: &str) -> (u8, String, Vec<String>) {
        let posted = Posted::default();
        let hooks = posted.clone();
        let mut out = Lines::default();
        let code = run_args(
            &full("{}", brief),
            Path::new("a project"),
            &mut input.as_bytes(),
            |_| hooks,
            &mut NoWait,
            &mut out,
        );
        let drawn = String::from_utf8(out.drawn).unwrap();
        let events = posted.0.borrow().clone();
        (code, drawn, events)
    }

    #[test]
    fn pos_the_tui_takes_the_alternate_screen_and_draws_each_line_of_input() {
        let (code, drawn, events) = play("fake tui now", "hi there\n/exit\n");

        assert_eq!(code, 0);
        assert!(drawn.starts_with("\x1b[?1049h\x1b[?2004h"), "{drawn:?}");
        assert!(drawn.contains("  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)"));
        assert!(drawn.contains("you typed: hi there"));
        assert!(!drawn.contains("you typed: /exit"));
        assert_eq!(events, ["SessionEnd"]);
    }

    #[test]
    fn neg_the_tui_with_no_input_ends_with_no_hook() {
        let (code, drawn, events) = play("fake tui now", "");

        assert_eq!(code, 0);
        assert!(drawn.contains("accept edits on"));
        assert!(!drawn.contains("you typed:"));
        assert!(events.is_empty(), "{events:?}");
    }

    #[test]
    fn pos_escapes_draws_every_sequence_between_the_two_words() {
        let (_, drawn, _) = play("fake escapes now", "");

        let start = drawn.find("before").unwrap();
        let end = drawn.find("after").unwrap();
        let between = &drawn[start..end];
        for sequence in [
            "\x1b[?1003h",
            "\x1b]52;",
            "\x1b]1337;",
            "\x1bP",
            "\x1b_",
            "\x1b^",
            "\x1bX",
            "\x1b[c",
            "\x1b[>c",
            "\x1b[6n",
            "\x1b[21t",
            "\x1b[?2026$p",
            "\x1b[>q",
            "\x1b[?u",
        ] {
            assert!(between.contains(sequence), "{sequence:?}");
        }
    }

    #[test]
    fn pos_trust_first_asks_before_any_hook_and_plays_say_hello_after_a_line() {
        let (code, drawn, events) = play("fake trust-first now", "\n/exit\n");

        assert_eq!(code, 0);
        let asked = drawn.find("Trust this folder?").unwrap();
        assert!(asked < drawn.find("accept edits on").unwrap());
        assert_eq!(
            events,
            [
                "UserPromptSubmit",
                "PreToolUse",
                "PostToolUse",
                "Stop",
                "SessionEnd"
            ]
        );
    }

    #[test]
    fn neg_trust_first_with_no_line_posts_no_hook() {
        let (code, drawn, events) = play("fake trust-first now", "");

        assert_eq!(code, 0);
        assert!(drawn.contains("Trust this folder?"));
        assert!(!drawn.contains("accept edits on"));
        assert!(events.is_empty(), "{events:?}");
    }
}
