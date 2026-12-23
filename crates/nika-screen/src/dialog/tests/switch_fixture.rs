//! "Switch model?" (`switchParts`, `switchScreen`, `inPlaceScreen`): over the input box, or in
//! its place with the footer as the last row.

use super::fixtures::{COLS, dim, fg, ptr, texts_rows};
use super::others::wrap_at;
use crate::fixture::{row, spans};
use crate::screen::Row;

pub(super) const TITLE: &str = "Switch model?";
pub(super) const FOOT: &str = "Enter to confirm \u{b7} Esc to cancel";
pub(super) const LEAD: &str = "Your next response will be slower and use more tokens";
pub(super) const AUTO: &str = "  \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)";
pub(super) const EIGHTH: &str = "\u{2594}";

pub(super) fn sentence(model: &str) -> String {
    format!(
        "This conversation is cached for the current model. Switching to {model} means the full history gets re-read."
    )
}

/// The rows from above the rule over the title to the footer.
pub(super) struct Switch {
    pub above: Vec<Row>,
    pub top: Vec<Row>,
    pub title: Vec<Row>,
    pub lead: Vec<Row>,
    pub gap1: Vec<Row>,
    pub sentence: Vec<Row>,
    pub gap2: Vec<Row>,
    pub opts: Vec<Row>,
    pub gap3: Vec<Row>,
    pub footer: Vec<Row>,
}

/// What a switch screen is built from.
#[derive(Clone)]
pub(super) struct Question {
    pub cols: u16,
    pub focus: usize,
    pub model: &'static str,
    /// Where the two sentences wrap; `None` is `cols - 4`.
    pub wrap: Option<u16>,
}

impl Default for Question {
    fn default() -> Self {
        Self {
            cols: COLS,
            focus: 1,
            model: "model-alpha",
            wrap: None,
        }
    }
}

fn indented(rows: &[String]) -> Vec<Row> {
    rows.iter().map(|t| row(&format!("  {t}"))).collect()
}

pub(super) fn line(glyph: &str, cols: u16) -> Row {
    spans(&[(&glyph.repeat(usize::from(cols)), fg(153))])
}

impl Question {
    pub(super) fn parts(&self) -> Switch {
        let wrap = self.wrap.unwrap_or_else(|| self.cols.saturating_sub(4));
        let option =
            |n: usize, label: String| row(&format!("  {} {n}. {label}", ptr(self.focus == n)));
        Switch {
            above: texts_rows(&["\u{23fa} All done.", ""]),
            top: vec![line("\u{2500}", self.cols)],
            title: vec![spans(&[(&format!("  {TITLE}"), fg(153))])],
            lead: indented(&wrap_at(LEAD, wrap)),
            gap1: texts_rows(&[""]),
            sentence: indented(&wrap_at(&sentence(self.model), wrap)),
            gap2: texts_rows(&[""]),
            opts: vec![
                option(1, format!("Yes, switch to {}", self.model)),
                option(2, "No, go back".to_owned()),
            ],
            gap3: texts_rows(&[""]),
            footer: vec![spans(&[(&format!("  {FOOT}"), fg(246))])],
        }
    }
}

impl Switch {
    pub(super) fn rows(&self) -> Vec<Row> {
        [
            &self.above,
            &self.top,
            &self.title,
            &self.lead,
            &self.gap1,
            &self.sentence,
            &self.gap2,
            &self.opts,
            &self.gap3,
            &self.footer,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
    }
}

/// What stands under the footer in the old shape.
pub(super) struct Below {
    pub lines: usize,
    pub status: Vec<String>,
    pub mode: &'static str,
}

impl Default for Below {
    fn default() -> Self {
        Self {
            lines: 1,
            status: Vec::new(),
            mode: AUTO,
        }
    }
}

/// The parts, then Claude's input box and its mode line.
pub(super) fn over_box(parts: &Switch, cols: u16, below: &Below) -> Vec<Row> {
    let mut rows = parts.rows();
    let rule = spans(&[(&"\u{2500}".repeat(usize::from(cols)), dim())]);
    rows.push(rule.clone());
    rows.push(row("\u{276f}"));
    rows.extend((1..below.lines).map(|i| row(&format!("  draft line {}", i + 1))));
    rows.push(rule);
    rows.extend(below.status.iter().map(|s| row(&format!("  {s}"))));
    rows.push(row(below.mode));
    rows
}

/// The default screen over the input box.
pub(super) fn screen_rows() -> Vec<Row> {
    let question = Question::default();
    over_box(&question.parts(), question.cols, &Below::default())
}

/// The parts with the rule over the title drawn with `glyph`: the shape drawn in place of the
/// input box.
pub(super) fn in_place(question: &Question, glyph: &str) -> Switch {
    let mut parts = question.parts();
    parts.top = vec![line(glyph, question.cols)];
    parts
}
