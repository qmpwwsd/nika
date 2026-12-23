//! The other shapes: review, plan, "Exit plan mode?", the auto-mode nudge and a step with a
//! preview, as `test/dialog.test.js` builds them.

use super::fixtures::{
    COLS, Mark, SUBMIT, Strip, dim, fg, plain_style, ptr, rule, strings, texts_rows,
};
use crate::fixture::{row, spans};
use crate::screen::{Row, Style};
use crate::text::width;

const PLAN_TEXT: &str = "Tell Claude what to change";

/// The review step.
pub(super) struct Review {
    pub cols: u16,
    pub tabs: Vec<String>,
    pub answered: Vec<usize>,
    pub focus: usize,
    pub bracket: bool,
    pub mark: Mark,
    pub current: usize,
    pub pairs: Vec<(String, String)>,
    pub heading: bool,
}

impl Default for Review {
    fn default() -> Self {
        Self {
            cols: COLS,
            tabs: strings(&["Project", "Tools"]),
            answered: vec![0, 1],
            focus: 1,
            bracket: false,
            mark: Mark::Bg,
            current: SUBMIT,
            pairs: vec![
                (
                    "Which project should I open?".to_owned(),
                    "web-shop".to_owned(),
                ),
                (
                    "Which checks should I run?".to_owned(),
                    "lint, my custom check".to_owned(),
                ),
            ],
            heading: true,
        }
    }
}

impl Review {
    pub(super) fn rows(&self) -> Vec<Row> {
        let mut rows = texts_rows(&["\u{23fa} Reviewing.", ""]);
        rows.push(rule(self.cols));
        rows.push(
            Strip {
                tabs: self.tabs.clone(),
                current: vec![self.current],
                answered: self.answered.clone(),
                submit: true,
                mark: self.mark,
                bracket: self.bracket,
            }
            .row(),
        );
        rows.push(row(""));
        if self.heading {
            rows.push(row("Review your answers"));
        }
        rows.push(row(""));
        for (q, a) in &self.pairs {
            rows.push(row(&format!(" \u{25cf} {q}")));
            rows.push(spans(&[(&format!("   \u{2192} {a}"), fg(114))]));
        }
        rows.push(row(""));
        rows.push(spans(&[("Ready to submit your answers?", dim())]));
        rows.push(row(""));
        rows.push(row(&format!("{} 1. Submit answers", ptr(self.focus == 1))));
        rows.push(row(&format!("{} 2. Cancel", ptr(self.focus == 2))));
        rows
    }
}

/// The plan approval.
#[derive(Clone)]
pub(super) struct Plan {
    pub cols: u16,
    pub above: Vec<Row>,
    pub labels: Vec<String>,
    pub intro: bool,
    pub d1: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            cols: COLS,
            above: texts_rows(&["\u{23fa} Here is my plan.", ""]),
            labels: strings(&["Yes, and use auto mode", "Yes, manually approve edits"]),
            intro: true,
            d1: true,
        }
    }
}

impl Plan {
    pub(super) fn rows(&self) -> Vec<Row> {
        let w = usize::from(self.cols - 4);
        let mut rows = self.above.clone();
        rows.push(spans(&[(
            &"\u{2594}".repeat(usize::from(self.cols - 20)),
            fg(153),
        )]));
        rows.push(row(""));
        rows.push(spans(&[(&format!("  {}", "\u{2500}".repeat(w)), fg(73))]));
        rows.push(row("   Ready to code?"));
        rows.push(row(""));
        if self.intro {
            rows.push(row("   Here is Claude's plan:"));
        }
        let dashed = spans(&[(&format!("  {}", "\u{254c}".repeat(w)), fg(239))]);
        if self.d1 {
            rows.push(dashed.clone());
        }
        rows.extend(texts_rows(&[
            "   - Reply with the single word done.",
            "   - Stop.",
        ]));
        rows.push(dashed);
        rows.extend((0..6).map(|_| row("")));
        rows.push(spans(&[(&format!("  {}", "\u{2500}".repeat(w)), fg(73))]));
        rows.push(row(
            "   Claude has written up a plan and is ready to execute. Would you like to proceed?",
        ));
        rows.push(row(""));
        for (j, l) in self.labels.iter().enumerate() {
            let lead = if j == 0 { "   \u{276f} " } else { "     " };
            rows.push(row(&format!("{lead}{}. {l}", j + 1)));
        }
        rows.push(row(&format!("     {}. {PLAN_TEXT}", self.labels.len() + 1)));
        rows.push(row("        shift+tab to approve with this feedback"));
        rows.push(row(""));
        rows.push(row("   ctrl+g to edit in Vim \u{b7} <plans>/demo-api.md"));
        rows
    }
}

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
    pub gap5: bool,
}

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
            gap5: true,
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
    fn boxed(&self) -> Vec<String> {
        let dash = |n| "\u{2500}".repeat(n);
        let mut out = vec![format!("\u{250c}{}\u{2510}", dash(self.w - 2))];
        for t in &self.rows {
            out.push(format!(
                "\u{2502} {t}{} \u{2502}",
                " ".repeat(self.w - 4 - width(t))
            ));
        }
        if self.hidden > 0 {
            let head = format!("\u{251c}{} \u{2702} {}", dash(3), dash(3));
            let word = format!("{} lines hidden", self.hidden);
            if self.divider == 2 {
                let first: Vec<&str> = word.split(' ').take(2).collect();
                out.push(format!("{head} {}", first.join(" ")));
                out.push("hidden \u{2524}".to_owned());
            } else {
                let used = width(&format!("{head} {word} "));
                let fill = dash((self.w - 1).saturating_sub(used).max(1));
                out.push(format!("{head} {word} {fill}\u{2524}"));
            }
        }
        out.push(format!("\u{2514}{}\u{2518}", dash(self.w - 2)));
        out
    }

    /// The options with the preview box beside them.
    fn beside(&self) -> Vec<Row> {
        let labels = ["Oval", "Box", "Star"];
        let boxed = self.boxed();
        let mut body = Vec::new();
        for i in 0..labels.len().max(boxed.len()) {
            let right = boxed.get(i).cloned().unwrap_or_default();
            body.push(match labels.get(i) {
                Some(label) => {
                    let left = format!("{} {}. {label}", ptr(i == 0), i + 1);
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
        let notes = self
            .note_rows
            .clone()
            .unwrap_or_else(|| strings(&["Notes: press n to add notes"]));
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
        rows.push(row(""));
        rows.push(rule(self.cols));
        rows.push(row("  Chat about this"));
        if self.gap5 {
            rows.push(row(""));
        }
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
