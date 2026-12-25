//! The state of the machine as rows, and the rows as the bytes that draw them.

use super::{Machine, ModeLine, Scene, Vim};

const HOME_AND_CLEAR: &str = "\x1b[H\x1b[2J";
const DIM: &str = "\x1b[2m";
const NOT_DIM: &str = "\x1b[22m";
/// The glyph of the box: Claude draws a no-break space after it.
const PROMPT: &str = "\u{276f}\u{a0}";
const INDENT: &str = "  ";
const RULE: &str = "\u{2500}";
/// The row of a running turn.
const SPINNER: &str = "\u{273b} Kneading\u{2026} (3s \u{b7} \u{2193} 12 tokens)";
const HINT: &str = " \u{b7} esc to interrupt";
const CYCLE: &str = " (shift+tab to cycle)";
const SEARCH: &str = "\u{2315} Filter history\u{2026}";
const SEARCH_HINT: &str = "\u{2191}/\u{2193} to navigate \u{b7} Enter to use \u{b7} \
    Esc to cancel \u{b7} ctrl+s to scope \u{b7} Esc i / for slash commands";
const PROMPT_HINT: &str = " Esc to cancel \u{b7} Tab to amend";

/// The rows of a screen and where the cursor is in them, both from 0.
struct Layout {
    rows: Vec<String>,
    cursor: (usize, usize),
}

impl Layout {
    /// Rows with the cursor at the start of the last one.
    fn of(rows: Vec<String>) -> Self {
        let last = rows.len().saturating_sub(1);
        Self {
            rows,
            cursor: (last, 0),
        }
    }
}

/// The whole screen. Rows that do not fit are cut at the top.
pub(super) fn frame(machine: &Machine) -> Vec<u8> {
    let Layout { rows, cursor } = machine.layout();
    let cut = rows.len().saturating_sub(usize::from(machine.state.rows));
    let shown = rows.get(cut..).unwrap_or_default().join("\r\n");
    let (row, col) = (cursor.0.saturating_sub(cut) + 1, cursor.1 + 1);
    format!("{HOME_AND_CLEAR}{shown}\x1b[{row};{col}H").into_bytes()
}

impl Machine {
    /// The columns of text in a row of the box.
    pub(super) fn text_width(&self) -> usize {
        usize::from(self.state.cols).saturating_sub(4).max(1)
    }

    fn layout(&self) -> Layout {
        let mut rows = self.printed.clone();
        if self.history {
            rows.extend([SEARCH.to_owned(), SEARCH_HINT.to_owned()]);
            return Layout::of(rows);
        }
        match &self.state.scene {
            Scene::Prompt { question, options } => {
                rows.push(format!(" {question}"));
                for (at, label) in options.iter().enumerate() {
                    let pointer = if at == 0 { '\u{276f}' } else { ' ' };
                    rows.push(format!(" {pointer} {}. {label}", at + 1));
                }
                rows.push(PROMPT_HINT.to_owned());
                Layout::of(rows)
            }
            Scene::None => self.boxed(rows, vec![self.mode_line()]),
            Scene::Rows { above, footer } => {
                rows.extend(above.iter().cloned());
                self.boxed(rows, footer.clone())
            }
        }
    }

    /// The spinner of a turn, the input box between its rules, and the footer, below `rows`.
    fn boxed(&self, mut rows: Vec<String>, footer: Vec<String>) -> Layout {
        if self.state.busy {
            rows.push(SPINNER.to_owned());
        }
        let rule = RULE.repeat(usize::from(self.state.cols));
        rows.push(rule.clone());
        let lines = self.draft_rows();
        let typed = lines.last().map_or(0, |line| line.chars().count());
        for (at, line) in lines.iter().enumerate() {
            let glyph = if at == 0 { PROMPT } else { INDENT };
            rows.push(format!("{glyph}{line}"));
        }
        // In vim normal mode the cursor stands on the last character.
        let typed = if self.state.vim == Vim::Normal {
            typed.saturating_sub(1)
        } else {
            typed
        };
        let cursor = (rows.len() - 1, INDENT.len() + typed);
        if let (Some(ghost), Some(last)) = (&self.state.ghost, rows.last_mut()) {
            last.extend([DIM, ghost, NOT_DIM]);
        }
        rows.push(rule);
        rows.extend(footer);
        Layout { rows, cursor }
    }

    /// The draft cut into the rows of the box: at each newline, and at the width of the box.
    fn draft_rows(&self) -> Vec<String> {
        let width = self.text_width();
        let mut rows = Vec::new();
        for line in self.state.draft.split('\n') {
            let chars: Vec<char> = line.chars().collect();
            if chars.is_empty() {
                rows.push(String::new());
            }
            rows.extend(chars.chunks(width).map(|row| row.iter().collect()));
        }
        rows
    }

    /// The last row. The interrupt hint shows only with an empty box outside vim insert mode.
    fn mode_line(&self) -> String {
        let state = &self.state;
        let vim = if state.vim == Vim::Insert {
            "-- INSERT -- "
        } else {
            ""
        };
        let phrase = match state.mode {
            ModeLine::Manual => "\u{23f8} manual mode on",
            ModeLine::AcceptEdits => "\u{23f5}\u{23f5} accept edits on",
            ModeLine::Plan => "\u{23f8} plan mode on",
            ModeLine::Auto => "\u{23f5}\u{23f5} auto mode on",
            ModeLine::Bypass => "\u{23f5}\u{23f5} bypass permissions on",
            ModeLine::Unreadable => "? for shortcuts",
        };
        let cycle = if state.mode == ModeLine::Unreadable {
            ""
        } else {
            CYCLE
        };
        let hinted = state.busy && state.draft.is_empty() && state.vim != Vim::Insert;
        let hint = if hinted { HINT } else { "" };
        format!("{INDENT}{vim}{phrase}{cycle}{hint}")
    }
}
