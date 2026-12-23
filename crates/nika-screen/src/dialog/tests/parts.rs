//! The parts of a synthetic question step.

use crate::screen::Row;

/// The parts of a question step, top to bottom.
pub(super) struct Parts {
    pub above: Vec<Row>,
    pub top: Vec<Row>,
    pub strip: Vec<Row>,
    pub gap1: Vec<Row>,
    pub question: Vec<Row>,
    pub gap2: Vec<Row>,
    pub options: Vec<Row>,
    pub sep: Vec<Row>,
    pub chat: Vec<Row>,
    pub gap3: Vec<Row>,
    pub footer: Vec<Row>,
}

impl Parts {
    pub(super) fn rows(&self) -> Vec<Row> {
        [
            &self.above,
            &self.top,
            &self.strip,
            &self.gap1,
            &self.question,
            &self.gap2,
            &self.options,
            &self.sep,
            &self.chat,
            &self.gap3,
            &self.footer,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
    }
}
