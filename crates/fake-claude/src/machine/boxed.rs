//! What the keys of a write do to the input box, the vim mode and the prompt. A key without a
//! known reaction is listed and changes nothing.

use super::{Machine, Scene, Vim};

const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";
const SHIFT_TAB: &str = "\x1b[Z";
const ENTER: char = '\r';
const BACKSPACE: char = '\x7f';
const CTRL_U: char = '\x15';
/// A paste, or a run of typed text in one write, of more characters than this or of this many
/// newlines is shown as a placeholder. `claude-tui.md` 1072-1076: at 1023 and 1024 typed
/// characters Claude keeps only the last 1 or 2; that is not modelled.
const PASTE_CHARS: usize = 800;
const PASTE_NEWLINES: usize = 3;

/// One key of a write.
enum Key<'a> {
    Paste(&'a str),
    /// A paste without its end mark.
    Unended,
    ShiftTab,
    Escape,
    /// Typed characters and newlines in a row.
    Run(&'a str),
    /// A run so long that Claude takes it for a paste.
    Burst(&'a str),
    Char(char),
    /// Any other escape sequence: an arrow, Home, Delete and the like.
    Other,
}

fn in_run(c: char) -> bool {
    c == '\n' || !c.is_control()
}

fn over_limits(text: &str) -> bool {
    text.chars().count() > PASTE_CHARS || text.matches('\n').count() >= PASTE_NEWLINES
}

/// The first key of `text` and what follows it.
fn key(text: &str) -> Option<(Key<'_>, &str)> {
    if let Some(rest) = text.strip_prefix(PASTE_START) {
        return Some(match rest.split_once(PASTE_END) {
            Some((pasted, rest)) => (Key::Paste(pasted), rest),
            None => (Key::Unended, ""),
        });
    }
    if let Some(rest) = text.strip_prefix(SHIFT_TAB) {
        return Some((Key::ShiftTab, rest));
    }
    if let Some(rest) = text.strip_prefix("\x1b[") {
        let mut chars = rest.chars();
        chars.find(|c| ('@'..='~').contains(c));
        return Some((Key::Other, chars.as_str()));
    }
    if let Some(rest) = text.strip_prefix("\x1bO") {
        let mut chars = rest.chars();
        if chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
            return Some((Key::Other, chars.as_str()));
        }
    }
    let mut chars = text.chars();
    let first = chars.next()?;
    if first == '\x1b' {
        return Some((Key::Escape, chars.as_str()));
    }
    if !in_run(first) {
        return Some((Key::Char(first), chars.as_str()));
    }
    let end = text.find(|c| !in_run(c)).unwrap_or(text.len());
    let (run, rest) = text.split_at_checked(end)?;
    Some((Key::Run(run), rest))
}

impl Machine {
    /// Does the keys of one write, in order, until the program ends.
    pub(super) fn press(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        let mut rest: &str = &text;
        while let Some((key, after)) = key(rest) {
            let raw = rest.strip_suffix(after).unwrap_or(rest);
            match key {
                Key::Run(run) if over_limits(run) => self.one(&Key::Burst(run), raw),
                Key::Run(run) => {
                    for (at, c) in run.char_indices() {
                        let raw = run.get(at..at + c.len_utf8()).unwrap_or_default();
                        self.one(&Key::Char(c), raw);
                    }
                }
                key => self.one(&key, raw),
            }
            rest = after;
        }
    }

    /// One key; `raw` is its text in the write.
    fn one(&mut self, key: &Key<'_>, raw: &str) {
        if self.exited {
            return;
        }
        let second = std::mem::take(&mut self.escaped);
        if self.history {
            if matches!(key, Key::Escape) {
                self.history = false;
            } else {
                self.unknown(raw);
            }
            return;
        }
        if matches!(key, Key::Unended) {
            self.unknown(raw);
            return;
        }
        if let Scene::Prompt { options, .. } = &self.state.scene {
            let count = options.len();
            self.answer(key, raw, count);
            return;
        }
        match *key {
            Key::Escape => self.escape(second, raw),
            Key::ShiftTab => self.next_mode(),
            Key::Paste(text) if self.state.paste_mode => self.paste(text),
            Key::Burst(text) => self.paste(text),
            Key::Char(c) if self.typed(c) => {}
            _ => self.unknown(raw),
        }
    }

    fn unknown(&mut self, raw: &str) {
        self.unhandled.push(raw.as_bytes().to_vec());
    }

    /// A key while a prompt of `count` options is open.
    fn answer(&mut self, key: &Key<'_>, raw: &str, count: usize) {
        let answers = match *key {
            Key::Escape => {
                self.state.busy = false;
                true
            }
            Key::ShiftTab | Key::Paste(_) | Key::Burst(_) | Key::Char(ENTER) => true,
            Key::Char(c) => {
                let digit = c.to_digit(10).and_then(|d| usize::try_from(d).ok());
                digit.is_some_and(|d| (1..=count).contains(&d))
            }
            _ => false,
        };
        if answers {
            self.answered.push(raw.as_bytes().to_vec());
            self.state.scene = Scene::None;
        } else {
            self.unknown(raw);
        }
    }

    /// Escape at the box; `second` says that the key before it was an Escape that found no turn.
    fn escape(&mut self, second: bool, raw: &str) {
        match self.state.vim {
            Vim::Insert => self.state.vim = Vim::Normal,
            _ if self.state.busy => self.state.busy = false,
            Vim::Normal => {}
            Vim::Off if !second => self.escaped = true,
            // A second Escape on an empty box may open Rewind, which was never seen.
            Vim::Off if self.state.draft.is_empty() => self.unknown(raw),
            Vim::Off => {
                self.state.draft.clear();
                self.state.ghost = None;
            }
        }
    }

    /// A typed character; false when the box has no known reaction to it.
    fn typed(&mut self, c: char) -> bool {
        if c == ENTER {
            self.enter();
            return true;
        }
        if self.state.vim == Vim::Normal {
            match c {
                'i' => self.state.vim = Vim::Insert,
                '/' if self.state.draft.is_empty() => self.history = true,
                _ => return false,
            }
            return true;
        }
        match c {
            BACKSPACE => {
                self.state.draft.pop();
                self.state.ghost = None;
            }
            CTRL_U => self.cut_row(),
            _ if c.is_control() => return false,
            _ => self.add(c.encode_utf8(&mut [0; 4])),
        }
        true
    }

    /// Adds text at the cursor, which is at the end.
    pub(super) fn add(&mut self, text: &str) {
        self.state.draft.push_str(text);
        self.state.ghost = None;
    }

    /// Removes from the start of the cursor's row to the cursor; at the start of a row, the
    /// newline before it.
    fn cut_row(&mut self) {
        self.state.ghost = None;
        let width = self.text_width();
        let draft = &mut self.state.draft;
        let start = draft.rfind('\n').map_or(0, |at| at + 1);
        let line = draft.get(start..).unwrap_or_default();
        let Some(last) = line.chars().count().checked_sub(1) else {
            draft.pop();
            return;
        };
        let keep = last / width * width;
        let end = line.char_indices().nth(keep).map_or(0, |(at, _)| at);
        draft.truncate(start + end);
    }

    fn paste(&mut self, text: &str) {
        if !over_limits(text) {
            self.add(&text.replace('\t', "    "));
            return;
        }
        self.pastes += 1;
        let number = self.pastes;
        let newlines = text.matches('\n').count();
        let lines = if newlines == 0 {
            String::new()
        } else {
            format!(" +{newlines} lines")
        };
        self.add(&format!("[Pasted text #{number}{lines}]"));
    }

    /// Sends the draft, or ends the program for `/exit`. An empty box sends nothing.
    fn enter(&mut self) {
        if self.state.draft == "/exit" {
            self.exited = true;
        } else if !self.state.draft.is_empty() {
            self.state.draft.clear();
            self.state.ghost = None;
            self.state.busy = true;
        }
    }

    fn next_mode(&mut self) {
        let cycle = &self.state.cycle;
        let now = cycle.iter().position(|&mode| mode == self.state.mode);
        let next = now.map_or(0, |at| (at + 1) % cycle.len());
        if let Some(&mode) = cycle.get(next) {
            self.state.mode = mode;
        }
    }
}
