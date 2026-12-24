//! The review step (`reviewParts`, S3 E, T0c 8.3), as named parts.

use super::fixtures::{COLS, Mark, SUBMIT, Strip, dim, fg, ptr, rule, strings, texts_rows};
use crate::fixture::{row, spans};
use crate::screen::{Row, Style};

/// The warning of 2.1.326.
pub(super) const WARN_OLD: &str = "\u{26a0} You have not answered all questions";
/// The warning of 2.1.329 and 2.1.330.
pub(super) const WARN_NEW: &str = "\u{26a0} Some questions are unanswered";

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
    pub warn: Option<String>,
    /// The 2.1.328 shape: no `Ready to submit your answers?` row.
    pub v328: bool,
}

pub(super) fn pairs_of(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|&(q, a)| (q.to_owned(), a.to_owned()))
        .collect()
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
            pairs: pairs_of(&[
                ("Which project should I open?", "web-shop"),
                ("Which checks should I run?", "lint, my custom check"),
            ]),
            warn: None,
            v328: false,
        }
    }
}

/// The parts of the review, top to bottom.
pub(super) struct ReviewParts {
    pub above: Vec<Row>,
    pub top: Vec<Row>,
    pub strip: Vec<Row>,
    pub gap1: Vec<Row>,
    pub heading: Vec<Row>,
    pub gap2: Vec<Row>,
    pub warn: Vec<Row>,
    pub pairs: Vec<Row>,
    pub gap3: Vec<Row>,
    pub ready: Vec<Row>,
    pub gap4: Vec<Row>,
    pub submit: Vec<Row>,
    pub cancel: Vec<Row>,
}

impl ReviewParts {
    pub(super) fn rows(&self) -> Vec<Row> {
        [
            &self.above,
            &self.top,
            &self.strip,
            &self.gap1,
            &self.heading,
            &self.gap2,
            &self.warn,
            &self.pairs,
            &self.gap3,
            &self.ready,
            &self.gap4,
            &self.submit,
            &self.cancel,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
    }
}

pub(super) fn question_row(text: &str) -> Row {
    row(&format!(" \u{25cf} {text}"))
}

pub(super) fn answer_row(text: &str) -> Row {
    spans(&[(&format!("   \u{2192} {text}"), fg(114))])
}

fn blank() -> Vec<Row> {
    texts_rows(&[""])
}

impl Review {
    pub(super) fn parts(&self) -> ReviewParts {
        let strip = Strip {
            tabs: self.tabs.clone(),
            current: vec![self.current],
            answered: self.answered.clone(),
            submit: true,
            mark: self.mark,
            bracket: self.bracket,
        }
        .row();
        let warn = self
            .warn
            .iter()
            .flat_map(|text| [spans(&[(text.as_str(), fg(220))]), Row::new(Vec::new())]);
        let pairs = self
            .pairs
            .iter()
            .flat_map(|(q, a)| [question_row(q), answer_row(a)]);
        let ready = |rows: Vec<Row>| if self.v328 { Vec::new() } else { rows };
        ReviewParts {
            above: texts_rows(&["\u{23fa} Reviewing.", ""]),
            top: vec![rule(self.cols)],
            strip: vec![strip],
            gap1: blank(),
            heading: vec![spans(&[("Review your answers", bold())])],
            gap2: blank(),
            warn: warn.collect(),
            pairs: pairs.collect(),
            gap3: blank(),
            ready: ready(vec![spans(&[("Ready to submit your answers?", dim())])]),
            gap4: ready(blank()),
            submit: vec![row(&format!("{} 1. Submit answers", ptr(self.focus == 1)))],
            cancel: vec![row(&format!("{} 2. Cancel", ptr(self.focus == 2)))],
        }
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        self.parts().rows()
    }
}

fn bold() -> Style {
    Style {
        bold: true,
        ..fg(231)
    }
}
