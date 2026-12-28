//! A key-driven stand-in for Claude's screen, for the tests of nika's guards.
//!
//! It takes the bytes nika would write to the agent and draws what Claude would then show. It
//! knows only what nika's tests need; what Claude does with a key stands in
//! `docs/contracts/claude-tui.md`. The key bytes and the layout texts are literals of this crate,
//! so a wrong table in nika fails a test instead of being copied here.
//!
//! The stand-in is never to be kinder than Claude. A key it does not know is listed in
//! [`Machine::unhandled`].
//!
//! It takes a second Escape in a row on a draft as clearing it. Claude needs 60 ms between the
//! two; the machine does not look at time.
//!
//! Not modelled:
//! - Text and Enter in one write send the text; on Claude this may read as a paste.
//! - Enter while a turn runs shows no queued-message row.
//! - An interrupt while Claude thinks does not put the prompt back into the box.
//! - `/ex` and Enter do not run `/exit`.
//! - `i` in vim NORMAL puts the cursor before the last character; here it stays at the end.
//!
//! The tests of the paste limits never failed before the code was there; they were checked by
//! changing the limits.

mod boxed;
mod draw;
#[cfg(test)]
mod tests;

/// The permission mode that the mode line names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModeLine {
    /// `manual mode on`.
    Manual,
    /// `accept edits on`.
    AcceptEdits,
    /// `plan mode on`.
    Plan,
    /// `auto mode on`.
    Auto,
    /// `bypass permissions on`.
    Bypass,
    /// A last row that names no mode.
    Unreadable,
}

/// The vim mode of the input box. Claude draws nothing for [`Vim::Normal`], so it looks like
/// [`Vim::Off`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vim {
    /// No vim mode.
    Off,
    /// `-- INSERT --` on the mode line.
    Insert,
    /// Keys are vim commands.
    Normal,
}

/// How the program starts.
pub struct Setup {
    /// The width of the terminal.
    pub cols: u16,
    /// The height of the terminal.
    pub rows: u16,
    /// The mode of the mode line.
    pub mode: ModeLine,
    /// The modes that Shift-Tab goes through, in order.
    pub cycle: Vec<ModeLine>,
    /// The vim mode.
    pub vim: Vim,
    /// Whether a turn runs.
    pub busy: bool,
    /// The text in the input box; the cursor is at its end.
    pub draft: String,
    /// Dim text after the draft, gone at the first edit.
    pub ghost: Option<String>,
    /// Whether the program asks for bracketed paste.
    pub paste_mode: bool,
    /// Whether the program uses the alternate screen.
    pub alt: bool,
    /// What stands on the screen besides the box.
    pub scene: Scene,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            cols: 120,
            rows: 40,
            mode: ModeLine::AcceptEdits,
            cycle: vec![ModeLine::Manual, ModeLine::AcceptEdits, ModeLine::Plan],
            vim: Vim::Off,
            busy: false,
            draft: String::new(),
            ghost: None,
            paste_mode: true,
            alt: true,
            scene: Scene::None,
        }
    }
}

/// What stands on the screen besides the input box.
pub enum Scene {
    /// Nothing: the box and the mode line.
    None,
    /// A permission prompt in the place of the box and the mode line.
    Prompt {
        /// The row above option 1; a real prompt's ends in `?`.
        question: String,
        /// The labels of options 1 to n.
        options: Vec<String>,
    },
    /// The box with other rows around it. Keys act on the box as without them.
    Rows {
        /// Rows above the box.
        above: Vec<String>,
        /// Rows below the box, in the place of the mode line.
        footer: Vec<String>,
    },
}

/// A way in which the program departs from reacting at once. `nth` counts writes from 1.
pub enum Quirk {
    /// The write is ignored.
    Swallow {
        /// The write.
        nth: usize,
    },
    /// Something else happens right after the write.
    Then {
        /// The write.
        nth: usize,
        /// What happens.
        act: Act,
    },
    /// The drawing of the write is kept back until [`Machine::late`]. A later drawing makes it
    /// void.
    Late {
        /// The write.
        nth: usize,
    },
}

/// Something that happens without nika writing.
pub enum Act {
    /// Someone else types this into the box.
    Type(String),
    /// A turn starts or ends.
    Busy(bool),
    /// The mode changes.
    Mode(ModeLine),
    /// Another scene opens.
    Scene(Scene),
    /// The program prints these rows above everything else.
    Rows(Vec<String>),
    /// The program ends.
    Exit,
}

/// The program: its state, its quirks and every write it got.
pub struct Machine {
    /// The state now; it starts as the given setup.
    state: Setup,
    quirks: Vec<Quirk>,
    log: Vec<Vec<u8>>,
    /// The rows printed above everything else.
    printed: Vec<String>,
    /// Whether the history search of vim normal mode is open.
    history: bool,
    /// How many paste placeholders there were.
    pastes: usize,
    /// Whether the last key was an Escape that found an idle box.
    escaped: bool,
    unhandled: Vec<Vec<u8>>,
    answered: Vec<Vec<u8>>,
    held: Vec<u8>,
    exited: bool,
}

impl Machine {
    /// A program that starts as `setup` says.
    #[must_use]
    pub fn new(setup: Setup, quirks: Vec<Quirk>) -> Self {
        Self {
            state: setup,
            quirks,
            log: Vec::new(),
            printed: Vec::new(),
            history: false,
            pastes: 0,
            escaped: false,
            unhandled: Vec::new(),
            answered: Vec::new(),
            held: Vec::new(),
            exited: false,
        }
    }

    /// The terminal modes and the whole screen, as Claude draws them at start. Empty once the
    /// program has ended.
    #[must_use]
    pub fn draw(&self) -> Vec<u8> {
        if self.exited {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.state.alt {
            out.extend_from_slice(b"\x1b[?1049h");
        }
        if self.state.paste_mode {
            out.extend_from_slice(b"\x1b[?2004h");
        }
        out.extend(draw::frame(self));
        out
    }

    /// Takes one write of nika's and gives what is drawn after it.
    pub fn input(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.log.push(bytes.to_vec());
        let nth = self.log.len();
        let swallowed = self
            .quirks
            .iter()
            .any(|quirk| matches!(quirk, Quirk::Swallow { nth: at } if *at == nth));
        if self.exited || swallowed {
            return Vec::new();
        }
        self.press(bytes);
        self.follow(nth);
        let drawn = self.redraw();
        let late = self
            .quirks
            .iter()
            .any(|quirk| matches!(quirk, Quirk::Late { nth: at } if *at == nth));
        if late {
            self.held = drawn;
            return Vec::new();
        }
        self.held.clear();
        drawn
    }

    /// Does what the `Then` quirks of write `nth` name.
    fn follow(&mut self, nth: usize) {
        let mut at = 0;
        while at < self.quirks.len() {
            if matches!(self.quirks.get(at), Some(Quirk::Then { nth: due, .. }) if *due == nth) {
                if let Quirk::Then { act, .. } = self.quirks.remove(at) {
                    self.happen(act);
                }
            } else {
                at += 1;
            }
        }
    }

    /// Makes something happen without nika, and gives what is drawn.
    pub fn act(&mut self, act: Act) -> Vec<u8> {
        self.happen(act);
        self.held.clear();
        self.redraw()
    }

    fn happen(&mut self, act: Act) {
        match act {
            Act::Type(text) => {
                self.escaped = false;
                self.add(&text);
            }
            Act::Busy(busy) => {
                self.escaped = false;
                self.state.busy = busy;
            }
            Act::Mode(mode) => self.state.mode = mode,
            Act::Scene(scene) => self.state.scene = scene,
            Act::Rows(rows) => self.printed.extend(rows),
            Act::Exit => self.exited = true,
        }
    }

    fn redraw(&self) -> Vec<u8> {
        if self.exited {
            Vec::new()
        } else {
            draw::frame(self)
        }
    }

    /// The output that `Late` quirks kept back.
    pub fn late(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }

    /// Every write, in order, as it came.
    #[must_use]
    pub fn log(&self) -> &[Vec<u8>] {
        &self.log
    }

    /// The bytes of every key the machine had no reaction for, in the state it was in, in order.
    /// Such a key changed nothing: what Claude does with it is not known here, so a test of
    /// nika's keys asserts that this is empty.
    #[must_use]
    pub fn unhandled(&self) -> &[Vec<u8>] {
        &self.unhandled
    }

    /// The bytes of every key that closed a prompt, Escape and digits included. Enter picks the
    /// marked option. What Shift-Tab and a paste do at a prompt is not recorded in
    /// `claude-tui.md`; the machine takes the bad case on purpose and counts them as answers.
    #[must_use]
    pub fn answered(&self) -> &[Vec<u8>] {
        &self.answered
    }

    /// Whether the program has ended.
    #[must_use]
    pub fn exited(&self) -> bool {
        self.exited
    }
}
