//! The plan approval, "Ready to code?" (`planParts`, S3 Q3, T0b 3.8), as named parts.

use super::fixtures::{COLS, dim, fg, ptr, strings, texts_rows};
use crate::fixture::{row, spans};
use crate::screen::{Row, Style};

pub(super) const PLAN_TEXT: &str = "Tell Claude what to change";

/// The plan approval.
#[derive(Clone)]
pub(super) struct Plan {
    pub cols: u16,
    pub focus: usize,
    pub value: Option<String>,
    pub hint: bool,
    pub prose: Vec<String>,
    pub blanks: usize,
    pub labels: Vec<String>,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            cols: COLS,
            focus: 1,
            value: None,
            hint: true,
            prose: strings(&["- Reply with the single word done.", "- Stop."]),
            blanks: 6,
            labels: strings(&["Yes, and use auto mode", "Yes, manually approve edits"]),
        }
    }
}

/// The parts of the plan, top to bottom.
pub(super) struct PlanParts {
    pub above: Vec<Row>,
    pub band: Vec<Row>,
    pub gap0: Vec<Row>,
    pub top: Vec<Row>,
    pub title: Vec<Row>,
    pub gap1: Vec<Row>,
    pub intro: Vec<Row>,
    pub d1: Vec<Row>,
    pub prose: Vec<Row>,
    pub d2: Vec<Row>,
    pub fill: Vec<Row>,
    pub rule: Vec<Row>,
    pub prompt: Vec<Row>,
    pub gap2: Vec<Row>,
    pub options: Vec<Row>,
    pub gap3: Vec<Row>,
    pub footer: Vec<Row>,
}

impl PlanParts {
    pub(super) fn rows(&self) -> Vec<Row> {
        [
            &self.above,
            &self.band,
            &self.gap0,
            &self.top,
            &self.title,
            &self.gap1,
            &self.intro,
            &self.d1,
            &self.prose,
            &self.d2,
            &self.fill,
            &self.rule,
            &self.prompt,
            &self.gap2,
            &self.options,
            &self.gap3,
            &self.footer,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
    }
}

fn blank() -> Vec<Row> {
    texts_rows(&[""])
}

impl Plan {
    fn options(&self) -> Vec<Row> {
        let mut out: Vec<Row> = self
            .labels
            .iter()
            .zip(1..)
            .map(|(label, n)| row(&format!("   {} {n}. {label}", ptr(self.focus == n))))
            .collect();
        let last = self.labels.len() + 1;
        let text = self.value.as_deref().unwrap_or(PLAN_TEXT);
        out.push(row(&format!(
            "   {} {last}. {text}",
            ptr(self.focus == last)
        )));
        if self.hint {
            out.push(spans(&[(
                "        shift+tab to approve with this feedback",
                dim(),
            )]));
        }
        out
    }

    pub(super) fn parts(&self) -> PlanParts {
        let width = usize::from(self.cols.saturating_sub(4));
        let line = |c: &str, style: Style| spans(&[(&format!("  {}", c.repeat(width)), style)]);
        let dashed = line("\u{254c}", fg(239));
        let band = "\u{2594}".repeat(usize::from(self.cols.saturating_sub(20)));
        PlanParts {
            above: texts_rows(&["\u{23fa} Here is my plan.", ""]),
            band: vec![spans(&[
                (&band, fg(153)),
                (" \u{25d0} medium \u{b7} /effort ", Style::default()),
                ("\u{2594}", fg(153)),
            ])],
            gap0: blank(),
            top: vec![line("\u{2500}", fg(73))],
            title: vec![spans(&[("   Ready to code?", fg(153))])],
            gap1: blank(),
            intro: texts_rows(&["   Here is Claude's plan:"]),
            d1: vec![dashed.clone()],
            prose: self.prose.iter().map(|p| row(&format!("   {p}"))).collect(),
            d2: vec![dashed],
            fill: (0..self.blanks).map(|_| row("")).collect(),
            rule: vec![line("\u{2500}", fg(73))],
            prompt: vec![spans(&[(
                "   Claude has written up a plan and is ready to execute. Would you like to proceed?",
                dim(),
            )])],
            gap2: blank(),
            options: self.options(),
            gap3: blank(),
            footer: vec![spans(&[(
                "   ctrl+g to edit in Vim \u{b7} <plans>/demo-api.md",
                dim(),
            )])],
        }
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        self.parts().rows()
    }

    /// The plan with these option rows in place of its own.
    pub(super) fn with_options(&self, rows: &[&str]) -> Vec<Row> {
        let mut parts = self.parts();
        parts.options = texts_rows(rows);
        parts.rows()
    }
}
