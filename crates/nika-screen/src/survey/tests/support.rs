//! The `screen` builder of `test/survey.test.js`.

use crate::fixture::{BoxFixture, row, screen, spans};
use crate::screen::{Color, Row, Screen, Style};
use crate::survey::{Survey, survey};
use crate::text::width;

pub(super) const Q: &str = "\u{25cf} How is Claude doing this session? (optional)";
pub(super) const O: &str = "  1: Bad    2: Fine   3: Good   0: Dismiss";
pub(super) const GHOST: &str = "Try \"write a test for <filepath>\"";
pub(crate) const PROMPT: &[&str] = &[
    "Edit file notes.txt",
    " Do you want to proceed?",
    " \u{276f} 1. Yes",
    "   2. Yes, allow all edits during this session",
    "   3. No",
    " Esc to cancel",
];
pub(super) const ASK_FOOTER: &str =
    "  Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel";
pub(super) const PLAN_FOOTER: &str = "ctrl+g to edit in Vim \u{b7} <plans>/demo-api.md";

/// The survey above the input box: `above`, the question, `between`, the options, the free rows,
/// the box, then `below`.
#[derive(Clone)]
pub(super) struct Shot {
    pub cols: u16,
    pub above: Vec<String>,
    pub q: Option<String>,
    pub between: Vec<String>,
    pub opt: Option<String>,
    pub free: Vec<String>,
    pub below: Vec<String>,
    pub lines: Vec<String>,
    pub ghost: Option<String>,
    pub insert: bool,
    pub label: Option<String>,
    pub footer: Option<String>,
}

pub(super) fn strings(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|&row| row.to_owned()).collect()
}

impl Default for Shot {
    fn default() -> Self {
        Self {
            cols: 120,
            above: strings(&["Done. Anything else?", ""]),
            q: Some(Q.to_owned()),
            between: Vec::new(),
            opt: Some(O.to_owned()),
            free: strings(&[""]),
            below: Vec::new(),
            lines: strings(&[""]),
            ghost: Some(GHOST.to_owned()),
            insert: false,
            label: None,
            footer: None,
        }
    }
}

impl Shot {
    /// The survey with these rows above it.
    pub(super) fn above(rows: &[&str]) -> Self {
        Self {
            above: strings(rows),
            ..Self::default()
        }
    }

    /// A box that holds these lines and no ghost text.
    pub(super) fn typed(lines: &[&str]) -> Self {
        Self {
            lines: strings(lines),
            ghost: None,
            ..Self::default()
        }
    }

    /// A pane of `cols` columns that wraps the question, and the options under 43 columns.
    pub(super) fn narrow(cols: u16) -> Self {
        let mut shot = Self {
            cols,
            q: Some("\u{25cf} How is Claude doing this session?".to_owned()),
            between: strings(&["  (optional)"]),
            ghost: None,
            ..Self::default()
        };
        if usize::from(cols) < width(O) {
            shot.opt = Some("  1: Bad    2: Fine   3: Good   0:".to_owned());
            shot.free = strings(&["  Dismiss", ""]);
        }
        shot
    }

    /// The rows above the box.
    fn prefix(&self) -> Vec<Row> {
        self.above
            .iter()
            .chain(self.q.iter())
            .chain(self.between.iter())
            .chain(self.opt.iter())
            .chain(self.free.iter())
            .map(|text| row(text))
            .collect()
    }

    pub(super) fn screen(&self) -> Screen {
        let (boxed, (col, at)) = BoxFixture {
            cols: self.cols,
            lines: self.lines.clone(),
            ghost: self.ghost.clone(),
            insert: self.insert,
            label: self.label.clone(),
            footer: self.footer.clone(),
        }
        .rows();
        let mut rows = self.prefix();
        let at = at + u16::try_from(rows.len()).unwrap();
        rows.extend(boxed);
        rows.extend(self.below.iter().map(|text| row(text)));
        screen(self.cols, rows, Some((col, at)))
    }

    /// The same above a `!` box.
    pub(super) fn bash(&self) -> Screen {
        let edge = Style {
            fg: Color::Index(211),
            ..Style::default()
        };
        let rule = "\u{2500}".repeat(usize::from(self.cols));
        let mut rows = self.prefix();
        let at = u16::try_from(rows.len() + 1).unwrap();
        rows.push(spans(&[(&rule, edge)]));
        rows.push(row("!\u{a0}"));
        rows.push(spans(&[(&rule, edge)]));
        rows.push(row("  acme-api  master"));
        rows.push(row("  ! for shell mode"));
        screen(self.cols, rows, Some((2, at)))
    }
}

/// Rows of text with the cursor on the first, as the prompt cases of the JS file have it.
pub(super) fn prompt_screen(rows: &[&str]) -> Screen {
    let rows = rows.iter().map(|text| row(text)).collect();
    screen(120, rows, Some((0, 0)))
}

/// Rows of text without a cursor.
pub(super) fn text_screen(rows: &[&str]) -> Screen {
    crate::fixture::screen_of(rows)
}

/// The `sig` and the row of a survey that must be ready.
pub(super) fn ready(shot: &Shot) -> (String, usize) {
    match survey(&shot.screen(), false) {
        Some(Survey::Ready { sig, top }) => (sig, top),
        other => panic!("not ready: {other:?}"),
    }
}
