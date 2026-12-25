//! [`Reading`]: what nika read on an agent's screen at one moment. It holds screen text and the
//! signature of typed text, so `Debug` gives kinds, flags and lengths only.

use std::fmt;

use nika_kernel::ids::PermissionMode;

use super::terminal::ScreenFacts;

/// The last row of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FooterRead {
    /// A mode line.
    Mode(PermissionMode),
    /// The mode line of a bypass mode: it is no mode nika offers.
    Bypass,
    /// The mode line of the `!` box.
    Shell,
    /// Anything else.
    Unknown,
}

/// The vim mode Claude shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VimRead {
    Insert,
    Normal,
}

/// A question Claude has open. `Unread`: a dialog nika cannot read. E5.2 T1 adds `Trust`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ask {
    /// A permission prompt.
    Prompt { bypass: bool },
    /// A question, plan or review dialog that nika reads.
    Dialog { notes_open: bool, bypass: bool },
    /// Claude's trust or import question.
    Confirm,
    /// A dialog nika cannot read.
    Unread { notes_open: bool },
}

/// What the input box holds.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum BoxText {
    Empty,
    /// The user's own text, unchanged.
    Text(String),
    /// Text nika cannot read whole.
    Unreadable,
}

impl fmt::Debug for BoxText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Empty"),
            Self::Text(text) => write!(f, "Text({} chars)", text.chars().count()),
            Self::Unreadable => f.write_str("Unreadable"),
        }
    }
}

/// The input box.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct BoxRead {
    pub(crate) text: BoxText,
    /// The `!` box.
    pub(crate) shell: bool,
    /// 16 hex of the text and the mode; empty when the text is unreadable.
    pub(crate) sig: String,
    pub(crate) cursor_at_end: bool,
    /// The box also shows text of Claude.
    pub(crate) ghost: bool,
}

/// The signature is a hash of typed text: it is left out.
impl fmt::Debug for BoxRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoxRead")
            .field("text", &self.text)
            .field("shell", &self.shell)
            .field("cursor_at_end", &self.cursor_at_end)
            .field("ghost", &self.ghost)
            .finish_non_exhaustive()
    }
}

/// One reading of the screen.
#[derive(Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one independent thing Claude shows per flag"
)]
pub(crate) struct Reading {
    pub(crate) footer: FooterRead,
    pub(crate) vim: Option<VimRead>,
    /// A turn runs.
    pub(crate) busy: bool,
    pub(crate) ask: Option<Ask>,
    /// The feedback survey takes the digits.
    pub(crate) survey: bool,
    /// The history search of vim normal mode is open.
    pub(crate) history: bool,
    /// The rows at the bottom mention bypass.
    pub(crate) bypass_window: bool,
    pub(crate) input: Option<BoxRead>,
    /// Claude's own screen.
    pub(crate) alt: bool,
    /// The program asks for bracketed paste.
    pub(crate) paste_mode: bool,
    /// 16 hex over all that a key's proof rests on: all of the above but `busy`, `alt` and
    /// `paste_mode`; the prompt's signature; a dialog's signature with its pointer and state;
    /// and the rows of what nika could not parse: every row under a confirm or unread dialog.
    pub(crate) sig: String,
}

impl Reading {
    /// Whether Claude waits for a message: a readable footer, no turn, nothing asked and a box.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by E5.1 T10"))]
    pub(crate) fn idle(&self) -> bool {
        self.footer != FooterRead::Unknown
            && !self.busy
            && self.ask.is_none()
            && self.input.is_some()
    }

    /// Whether a prompt, or a dialog or confirm that nika reads or not, is open.
    pub(crate) fn asks(&self) -> bool {
        self.ask.is_some()
    }

    /// Whether the box of a message holds exactly `text` and no text of Claude.
    #[cfg_attr(not(test), expect(dead_code, reason = "used by E5.1 T10"))]
    pub(crate) fn box_reads(&self, text: &str) -> bool {
        self.input.as_ref().is_some_and(|input| {
            !input.shell
                && !input.ghost
                && match &input.text {
                    BoxText::Empty => text.is_empty(),
                    BoxText::Text(held) => held == text,
                    BoxText::Unreadable => false,
                }
        })
    }

    /// What the host's table needs of it.
    pub(crate) fn facts(&self) -> ScreenFacts {
        ScreenFacts {
            needs_you: self.asks(),
        }
    }
}

impl fmt::Debug for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reading")
            .field("footer", &self.footer)
            .field("vim", &self.vim)
            .field("busy", &self.busy)
            .field("ask", &self.ask)
            .field("survey", &self.survey)
            .field("history", &self.history)
            .field("bypass_window", &self.bypass_window)
            .field("input", &self.input)
            .field("alt", &self.alt)
            .field("paste_mode", &self.paste_mode)
            .finish_non_exhaustive()
    }
}

/// A reading of an idle screen with an empty box, for tests.
#[cfg(test)]
pub(crate) fn idle_reading() -> Reading {
    Reading {
        footer: FooterRead::Mode(PermissionMode::AcceptEdits),
        vim: None,
        busy: false,
        ask: None,
        survey: false,
        history: false,
        bypass_window: false,
        input: Some(BoxRead {
            text: BoxText::Empty,
            shell: false,
            sig: String::new(),
            cursor_at_end: true,
            ghost: false,
        }),
        alt: true,
        paste_mode: true,
        sig: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Ask, BoxRead, BoxText, FooterRead, Reading, idle_reading};

    fn with_text(text: &str) -> Reading {
        let mut reading = idle_reading();
        reading.input = Some(BoxRead {
            text: BoxText::Text(text.to_owned()),
            shell: false,
            sig: "0123456789abcdef".to_owned(),
            cursor_at_end: true,
            ghost: false,
        });
        reading
    }

    #[test]
    fn pos_idle_needs_a_readable_footer_a_box_and_nothing_asked() {
        assert!(idle_reading().idle());
        assert!(with_text("a draft").idle());
        for footer in [FooterRead::Bypass, FooterRead::Shell] {
            let reading = Reading {
                footer,
                ..idle_reading()
            };
            assert!(reading.idle(), "{footer:?}");
        }
    }

    #[test]
    fn neg_each_missing_part_is_not_idle() {
        let asks = [
            Ask::Prompt { bypass: false },
            Ask::Dialog {
                notes_open: false,
                bypass: false,
            },
            Ask::Confirm,
            Ask::Unread { notes_open: false },
        ];
        let mut missing = vec![
            Reading {
                footer: FooterRead::Unknown,
                ..idle_reading()
            },
            Reading {
                busy: true,
                ..idle_reading()
            },
            Reading {
                input: None,
                ..idle_reading()
            },
        ];
        missing.extend(asks.map(|ask| Reading {
            ask: Some(ask),
            ..idle_reading()
        }));
        for reading in missing {
            assert!(!reading.idle(), "{reading:?}");
        }
        for ask in asks {
            let reading = Reading {
                ask: Some(ask),
                ..idle_reading()
            };
            assert!(reading.asks(), "{ask:?}");
            assert!(reading.facts().needs_you, "{ask:?}");
        }
        assert!(!idle_reading().asks());
        assert!(!idle_reading().facts().needs_you);
    }

    #[test]
    fn pos_a_box_reads_exactly_its_own_text() {
        assert!(with_text("abc").box_reads("abc"));
        assert!(idle_reading().box_reads(""));
    }

    #[test]
    fn neg_a_box_with_other_text_a_ghost_a_shell_or_no_box_does_not_read() {
        assert!(!with_text("abc").box_reads("ab"));
        assert!(!with_text("abc").box_reads(""));
        assert!(!idle_reading().box_reads("abc"));
        let changes: [fn(&mut BoxRead); 3] = [
            |input| input.ghost = true,
            |input| input.shell = true,
            |input| input.text = BoxText::Unreadable,
        ];
        for change in changes {
            let mut reading = with_text("abc");
            reading.input.iter_mut().for_each(change);
            assert!(!reading.box_reads("abc"), "{reading:?}");
        }
        let gone = Reading {
            input: None,
            ..idle_reading()
        };
        assert!(!gone.box_reads(""));
    }

    #[test]
    fn neg_debug_of_a_reading_shows_no_text() {
        let mut reading = with_text("canary-7319");
        reading.sig = "fedcba9876543210".to_owned();
        let text = format!("{reading:?}");
        assert!(!text.contains("canary"), "{text}");
        assert!(!text.contains("0123456789abcdef"), "{text}");
        assert!(!text.contains("fedcba9876543210"), "{text}");
        assert!(text.contains("11 chars"), "{text}");
    }
}
