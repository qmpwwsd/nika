//! The other shapes: "Exit plan mode?", the auto-mode nudge and a step with a preview, as
//! `test/dialog.test.js` builds them.

use super::fixtures::{COLS, Mark, Strip, dim, plain_style, ptr, rule, strings, texts_rows};
use crate::fixture::{row, spans};
use crate::screen::{Row, Style};
use crate::text::width;

/// "Exit plan mode?".
pub(super) fn exit_rows(focus: usize) -> Vec<Row> {
    texts_rows(&[
        "\u{23fa} Done planning.",
        "",
        &format!("  {}", "\u{2500}".repeat(116)),
        "   Exit plan mode?",
        "",
        "    Claude wants to exit plan mode",
        "",
        &format!(
            "    {} 1. Yes, and switch to default (ask each time) for this session",
            ptr(focus == 1)
        ),
        &format!("    {} 2. No", ptr(focus == 2)),
    ])
}

/// The auto-mode nudge: its footer is above the input box of `boxed` rows.
pub(super) fn nudge_rows(boxed: usize) -> Vec<Row> {
    let mut rows = texts_rows(&["\u{23fa} All done.", ""]);
    rows.push(rule(COLS));
    rows.extend(texts_rows(&[
        "  Teach auto mode about your environment?",
        "",
        "  Auto mode works better when it knows your environment. Takes about a minute.",
        "",
        "  \u{276f} 1. Yes",
        "    2. Not now",
        "    3. Don't show again",
        "",
        "  Enter to confirm \u{b7} Esc to cancel",
    ]));
    rows.push(rule(COLS));
    rows.push(row("\u{276f}"));
    rows.extend((0..boxed - 1).map(|i| row(&format!("  draft line {}", i + 2))));
    rows.push(rule(COLS));
    rows.push(row(
        "  -- INSERT -- \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)",
    ));
    rows
}

/// A question step with a preview (`previewParts`).
#[derive(Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches of one synthetic screen, as `previewParts` has them"
)]
pub(super) struct Preview {
    pub cols: u16,
    pub x: usize,
    pub w: usize,
    pub tabs: Vec<String>,
    pub current: usize,
    pub answered: Vec<usize>,
    pub rows: Vec<String>,
    pub hidden: usize,
    pub divider: usize,
    pub note_rows: Option<Vec<String>>,
    pub editing: bool,
    pub footer: Option<Vec<String>>,
    pub named: bool,
    pub question: Vec<Row>,
    pub labels: Vec<String>,
    /// The options that carry the answered tick.
    pub ticks: Vec<usize>,
    /// The option with the pointer.
    pub focus: usize,
    /// The pointer is on `Chat about this` too.
    pub chat: bool,
    pub fallback: bool,
    /// The note: `None` shows the hint, empty shows the placeholder.
    pub note: Option<String>,
    /// The rows between the Notes rows and the rule.
    pub gap4: Vec<String>,
    /// The rows between `Chat about this` and the footer.
    pub gap5: Vec<String>,
}

/// Claude's line for a preview it cannot show.
pub(super) const FALLBACK: &str =
    "(can't show the full preview \u{b7} compare the labels and descriptions instead)";

impl Default for Preview {
    fn default() -> Self {
        Self {
            cols: 119,
            x: 34,
            w: 44,
            tabs: strings(&["Fruit", "Shape", "Size"]),
            current: 1,
            answered: Vec::new(),
            rows: strings(&["( oval )", "", "  long and round"]),
            hidden: 0,
            divider: 1,
            note_rows: None,
            editing: false,
            footer: None,
            named: true,
            question: super::fixtures::question_rows(&["Pick a shape"]),
            labels: strings(&["Oval", "Box", "Star"]),
            ticks: Vec::new(),
            focus: 1,
            chat: false,
            fallback: false,
            note: None,
            gap4: strings(&[""]),
            gap5: strings(&[""]),
        }
    }
}

/// The footer of a preview step.
pub(super) fn preview_footer(editing: bool) -> String {
    let extra = if editing {
        " \u{b7} ctrl+g to edit in Vim"
    } else {
        ""
    };
    format!(
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} n to add notes \u{b7} Tab to switch questions{extra} \u{b7} Esc to cancel"
    )
}

/// Greedy word wrap at `cols` cells.
pub(super) fn wrap_at(text: &str, cols: u16) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for word in text.split(' ') {
        if current.is_empty() {
            current = word.to_owned();
        } else if width(&current) + 1 + width(word) <= usize::from(cols) {
            current = format!("{current} {word}");
        } else {
            out.push(std::mem::replace(&mut current, word.to_owned()));
        }
    }
    out.push(current);
    out
}

impl Preview {
    /// The width of the box: the fallback line is one row, so its box is as wide as that needs.
    pub(super) fn box_width(&self) -> usize {
        if self.fallback && self.w == 44 {
            width(FALLBACK) + 4
        } else {
            self.w
        }
    }

    fn boxed(&self) -> Vec<String> {
        let dash = |n| "\u{2500}".repeat(n);
        let w = self.box_width();
        let mut out = vec![format!("\u{250c}{}\u{2510}", dash(w - 2))];
        let fallback = [FALLBACK.to_owned()];
        let shown = if self.fallback {
            &fallback[..]
        } else {
            &self.rows
        };
        for t in shown {
            out.push(format!(
                "\u{2502} {t}{} \u{2502}",
                " ".repeat(w - 4 - width(t))
            ));
        }
        if self.hidden > 0 && !self.fallback {
            let head = format!("\u{251c}{} \u{2702} {}", dash(3), dash(3));
            let lines = if self.hidden == 1 { "line" } else { "lines" };
            let word = format!("{} {lines} hidden", self.hidden);
            if self.divider == 2 {
                let first: Vec<&str> = word.split(' ').take(2).collect();
                out.push(format!("{head} {}", first.join(" ")));
                out.push("hidden \u{2524}".to_owned());
            } else {
                let used = width(&format!("{head} {word} "));
                let fill = dash((w - 1).saturating_sub(used).max(1));
                out.push(format!("{head} {word} {fill}\u{2524}"));
            }
        }
        out.push(format!("\u{2514}{}\u{2518}", dash(w - 2)));
        out
    }

    /// The options with the preview box beside them.
    fn beside(&self) -> Vec<Row> {
        let boxed = self.boxed();
        let mut body = Vec::new();
        for i in 0..self.labels.len().max(boxed.len()) {
            let right = boxed.get(i).cloned().unwrap_or_default();
            body.push(match self.labels.get(i) {
                Some(label) => {
                    let tick = if self.ticks.contains(&(i + 1)) {
                        " \u{2714}"
                    } else {
                        ""
                    };
                    let pointer = ptr(self.focus == i + 1);
                    let left = format!("{pointer} {}. {label}{tick}", i + 1);
                    let gap = " ".repeat(self.x.saturating_sub(width(&left)));
                    spans(&[
                        (&left, plain_style()),
                        (&gap, plain_style()),
                        (&right, dim()),
                    ])
                }
                None if right.is_empty() => row(""),
                None => row(&format!("{}{right}", " ".repeat(self.x))),
            });
        }
        body
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        let body = self.beside();
        let note = match self.note.as_deref() {
            None => "press n to add notes",
            Some("") => "Add notes on this design\u{2026}",
            Some(text) => text,
        };
        let notes = self
            .note_rows
            .clone()
            .unwrap_or_else(|| vec![format!("Notes: {note}")]);
        let mut rows = texts_rows(&["\u{23fa} I have a question first.", ""]);
        rows.push(rule(self.cols));
        rows.push(
            Strip {
                tabs: self.tabs.clone(),
                current: vec![self.current],
                answered: self.answered.clone(),
                submit: self.tabs.len() > 1,
                mark: Mark::Bg,
                bracket: false,
            }
            .row(),
        );
        rows.push(row(""));
        rows.extend(self.question.clone());
        rows.push(row(""));
        rows.extend(body);
        rows.push(row(""));
        for (j, t) in notes.iter().enumerate() {
            let indent = if j == 0 { self.x } else { self.x + 7 };
            rows.push(row(&format!("{}{t}", " ".repeat(indent))));
        }
        rows.extend(self.gap4.iter().map(|t| row(t)));
        rows.push(rule(self.cols));
        rows.push(row(&format!("{} Chat about this", ptr(self.chat))));
        rows.extend(self.gap5.iter().map(|t| row(t)));
        let footer = self
            .footer
            .clone()
            .unwrap_or_else(|| wrap_at(&preview_footer(self.editing), self.cols));
        rows.extend(footer.iter().map(|f| spans(&[(f, dim())])));
        if self.named {
            let dashes = "\u{2500}".repeat(usize::from(self.cols).saturating_sub(10).max(2));
            rows.push(spans(&[(
                &format!("{dashes} demo \u{2500}"),
                Style {
                    dim: true,
                    ..Style::default()
                },
            )]));
        }
        rows
    }
}

pub(super) fn pv_80() -> Preview {
    Preview {
        cols: 80,
        hidden: 4,
        ..Preview::default()
    }
}

pub(super) fn pv_52() -> Preview {
    Preview {
        cols: 52,
        x: 29,
        w: 18,
        hidden: 10,
        divider: 2,
        rows: strings(&["+-------------", "---+", "|"]),
        note_rows: Some(strings(&["Notes: press n to add", "notes"])),
        ..Preview::default()
    }
}
