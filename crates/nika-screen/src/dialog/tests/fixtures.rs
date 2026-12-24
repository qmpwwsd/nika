//! Synthetic dialog screens: the parts of `askParts`, `reviewParts` and friends of
//! `test/dialog.test.js`, so that a test can replace or drop one part.

use crate::fixture::{row, spans};
use crate::screen::{Color, Row, Style};

pub(super) const COLS: u16 = 120;
/// The focus on a multi question's button row.
pub(super) const BUTTON: usize = 100;
/// The Submit token as the current tab of a strip.
pub(super) const SUBMIT: usize = 100;

pub(super) fn plain_style() -> Style {
    Style::default()
}

pub(super) fn fg(index: u8) -> Style {
    Style {
        fg: Color::Index(index),
        ..Style::default()
    }
}

pub(super) fn dim() -> Style {
    fg(246)
}

fn accent() -> Style {
    fg(153)
}

fn bold() -> Style {
    Style {
        bold: true,
        fg: Color::Index(231),
        ..Style::default()
    }
}

/// How the current tab of a strip is marked.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mark {
    Bg,
    Reverse,
    Both,
    None,
}

impl Mark {
    pub(super) fn style(self) -> Style {
        let bg = Style {
            fg: Color::Index(16),
            bg: Color::Index(153),
            ..Style::default()
        };
        match self {
            Mark::Bg => bg,
            Mark::Reverse => Style {
                reverse: true,
                ..Style::default()
            },
            Mark::Both => Style {
                reverse: true,
                ..bg
            },
            Mark::None => Style::default(),
        }
    }
}

/// The tab strip.
pub(super) struct Strip {
    pub tabs: Vec<String>,
    pub current: Vec<usize>,
    pub answered: Vec<usize>,
    pub submit: bool,
    pub mark: Mark,
    pub bracket: bool,
}

impl Strip {
    pub(super) fn row(&self) -> Row {
        let styled = |on: bool| if on { self.mark.style() } else { plain_style() };
        let mut parts: Vec<(String, Style)> = Vec::new();
        if self.submit {
            parts.push(("\u{2190} ".to_owned(), plain_style()));
        }
        for (n, header) in self.tabs.iter().enumerate() {
            if n > 0 {
                parts.push((" ".to_owned(), plain_style()));
            }
            let glyph = if self.answered.contains(&n) {
                '\u{2612}'
            } else {
                '\u{2610}'
            };
            parts.push((
                format!(" {glyph} {header} "),
                styled(self.current.contains(&n)),
            ));
        }
        if self.submit {
            let submit = (
                " \u{2714} Submit ".to_owned(),
                styled(self.current.contains(&SUBMIT)),
            );
            if self.bracket {
                parts.push(("[".to_owned(), plain_style()));
                parts.push(submit);
                parts.push(("]".to_owned(), plain_style()));
            } else {
                parts.push((" ".to_owned(), plain_style()));
                parts.push(submit);
            }
            parts.push((" \u{2192}".to_owned(), plain_style()));
        }
        let parts: Vec<(&str, Style)> = parts.iter().map(|(t, s)| (t.as_str(), *s)).collect();
        spans(&parts)
    }
}

pub(super) fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|&s| s.to_owned()).collect()
}

pub(super) fn rule(cols: u16) -> Row {
    spans(&[(&"\u{2500}".repeat(usize::from(cols)), dim())])
}

pub(super) fn texts_rows(items: &[&str]) -> Vec<Row> {
    items.iter().map(|&s| row(s)).collect()
}

/// An option of a question.
#[derive(Clone)]
pub(super) struct Opt {
    pub label: String,
    pub desc: Vec<String>,
}

pub(super) fn opt(label: &str, desc: &[&str]) -> Opt {
    Opt {
        label: label.to_owned(),
        desc: strings(desc),
    }
}

pub(super) fn opts() -> Vec<Opt> {
    vec![
        opt("acme-api", &["Open the acme-api project."]),
        opt("web-shop", &["Open the web-shop project."]),
        opt("demo-api", &["Open the demo-api project."]),
    ]
}

pub(super) fn checks() -> Vec<Opt> {
    vec![
        opt("lint", &["Run the linter."]),
        opt("test", &["Run the tests."]),
        opt("build", &["Build the project."]),
    ]
}

/// The footer of a question step.
pub(super) fn footer_text(nav: &str, insert: bool, ctrl: bool) -> String {
    let mut text = String::new();
    if insert {
        text.push_str("-- INSERT -- \u{b7} ");
    }
    for part in ["Enter to select \u{b7} ", nav, " to navigate"] {
        text.push_str(part);
    }
    if ctrl {
        text.push_str(" \u{b7} ctrl+g to edit in Vim");
    }
    if !insert {
        text.push_str(" \u{b7} Esc to cancel");
    }
    text
}

pub(super) const UPDOWN: &str = "\u{2191}/\u{2193}";

/// A question step.
#[derive(Clone)]
pub(super) struct Ask {
    pub cols: u16,
    pub tabs: Vec<String>,
    pub current: Vec<usize>,
    pub answered: Vec<usize>,
    pub mark: Mark,
    pub bracket: bool,
    pub multi: bool,
    pub question: Vec<Row>,
    pub options: Vec<Opt>,
    pub checks: Vec<usize>,
    pub ticks: Vec<usize>,
    pub text: Option<Vec<String>>,
    pub button: &'static str,
    pub focus: usize,
    pub insert: bool,
    pub above: Vec<Row>,
    pub submit: Option<bool>,
    pub nav: Option<&'static str>,
    pub ctrl: Option<bool>,
    pub footer: Option<Vec<String>>,
}

pub(super) fn question_rows(items: &[&str]) -> Vec<Row> {
    items.iter().map(|&q| spans(&[(q, bold())])).collect()
}

impl Default for Ask {
    fn default() -> Self {
        Self {
            cols: COLS,
            tabs: strings(&["Project", "Tools"]),
            current: vec![0],
            answered: Vec::new(),
            mark: Mark::Bg,
            bracket: false,
            multi: false,
            question: question_rows(&["Which project should I open?"]),
            options: opts(),
            checks: Vec::new(),
            ticks: Vec::new(),
            text: None,
            button: "Next",
            focus: 1,
            insert: false,
            above: texts_rows(&["\u{23fa} I have a question first.", ""]),
            submit: None,
            nav: None,
            ctrl: None,
            footer: None,
        }
    }
}

pub(super) use super::parts::Parts;

pub(super) fn ptr(on: bool) -> &'static str {
    if on { "\u{276f}" } else { " " }
}

impl Ask {
    fn option_rows(&self) -> Vec<Row> {
        let indent = " ".repeat(if self.multi { 9 } else { 5 });
        let mut out = Vec::new();
        for (j, o) in self.options.iter().enumerate() {
            let n = j + 1;
            let focused = self.focus == n;
            let boxed = match (self.multi, self.checks.contains(&n)) {
                (false, _) => "",
                (true, true) => "[\u{2714}] ",
                (true, false) => "[ ] ",
            };
            let tick = if !self.multi && self.ticks.contains(&n) {
                " \u{2714}"
            } else {
                ""
            };
            out.push(spans(&[
                (ptr(focused), accent()),
                (" ", plain_style()),
                (&format!("{n}."), dim()),
                (
                    &format!(" {boxed}{}{tick}", o.label),
                    if focused { accent() } else { plain_style() },
                ),
            ]));
            out.extend(
                o.desc
                    .iter()
                    .map(|d| spans(&[(&format!("{indent}{d}"), dim())])),
            );
        }
        out
    }

    fn text_rows(&self) -> Vec<Row> {
        let indent = " ".repeat(if self.multi { 9 } else { 5 });
        let n = self.options.len() + 1;
        let boxed = match (self.multi, self.text.is_some()) {
            (false, _) => "",
            (true, true) => "[\u{2714}] ",
            (true, false) => "[ ] ",
        };
        let placeholder = if self.multi {
            "Type something"
        } else {
            "Type something."
        };
        let lines = self
            .text
            .clone()
            .unwrap_or_else(|| vec![placeholder.to_owned()]);
        let empty = Style {
            dim: self.text.is_none(),
            ..Style::default()
        };
        let mut out = Vec::new();
        for (j, line) in lines.iter().enumerate() {
            if j == 0 {
                out.push(spans(&[
                    (ptr(self.focus == n), accent()),
                    (" ", plain_style()),
                    (&format!("{n}."), dim()),
                    (&format!(" {boxed}"), plain_style()),
                    (line, empty),
                ]));
            } else {
                out.push(row(&format!("{indent}{line}")));
            }
        }
        if self.multi {
            out.push(if self.focus == BUTTON {
                spans(&[
                    ("\u{276f}", accent()),
                    ("    ", plain_style()),
                    (self.button, bold()),
                ])
            } else {
                spans(&[(&format!("     {}", self.button), bold())])
            });
        }
        out
    }

    pub(super) fn parts(&self) -> Parts {
        let several = self.tabs.len() > 1;
        let submit = self.submit.unwrap_or(several || self.multi);
        let nav = self
            .nav
            .unwrap_or(if several { "Tab/Arrow keys" } else { UPDOWN });
        let ctrl = self
            .ctrl
            .unwrap_or(self.focus == self.options.len() + 1 || self.focus == BUTTON);
        let footer = self
            .footer
            .clone()
            .unwrap_or_else(|| vec![footer_text(nav, self.insert, ctrl)]);
        let mut options = self.option_rows();
        options.extend(self.text_rows());
        let chat = self.options.len() + 2;
        Parts {
            above: self.above.clone(),
            top: vec![rule(self.cols)],
            strip: vec![
                Strip {
                    tabs: self.tabs.clone(),
                    current: self.current.clone(),
                    answered: self.answered.clone(),
                    submit,
                    mark: self.mark,
                    bracket: self.bracket,
                }
                .row(),
            ],
            gap1: texts_rows(&[""]),
            question: self.question.clone(),
            gap2: texts_rows(&[""]),
            options,
            sep: vec![rule(self.cols)],
            chat: vec![row(&format!(
                "{} {chat}. Chat about this",
                ptr(self.focus == chat)
            ))],
            gap3: texts_rows(&[""]),
            footer: footer.iter().map(|f| spans(&[(f, dim())])).collect(),
        }
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        self.parts().rows()
    }
}

pub(super) fn ask() -> Ask {
    Ask::default()
}

pub(super) use super::reading::*;
