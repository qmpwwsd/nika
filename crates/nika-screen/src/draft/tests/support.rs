//! `boxRows` of `test/helpers.js` with styled lines.

pub(super) use super::breaks::{run, sentence, widths, wrap, wrap_model};
use crate::draft::{BoxMode, Draft, DraftText, InputBox, Unreadable, draft};
use crate::screen::{Cell, Color, Cursor, Row, Screen, Style};
use crate::text::{sig16, width};

/// The glyph and the no-break space Claude draws after it.
pub(super) const PROMPT: &str = "\u{276f}\u{a0}";
/// The usable text width at 120 columns.
pub(super) const W: usize = 116;
/// The mode line of a plain box.
pub(super) const AUTO: &str = "\u{23f5}\u{23f5} auto mode on (shift+tab to cycle)";

pub(super) type Spans = Vec<(String, Style)>;

pub(super) fn dim() -> Style {
    Style {
        dim: true,
        ..Style::default()
    }
}

pub(super) fn reverse() -> Style {
    Style {
        reverse: true,
        ..Style::default()
    }
}

pub(super) fn bold() -> Style {
    Style {
        bold: true,
        ..Style::default()
    }
}

pub(super) fn fg(index: u8) -> Style {
    Style {
        fg: Color::Index(index),
        ..Style::default()
    }
}

/// A row of styled texts.
pub(super) fn styled(parts: &[(&str, Style)]) -> Spans {
    parts
        .iter()
        .map(|&(text, style)| (text.to_owned(), style))
        .collect()
}

/// A row of one plain text.
pub(super) fn txt(text: &str) -> Spans {
    styled(&[(text, Style::default())])
}

/// A row of one dim text.
pub(super) fn faint(text: &str) -> Spans {
    styled(&[(text, dim())])
}

/// The plain rule row.
pub(super) fn rule(cols: u16) -> Spans {
    styled(&[(&"\u{2500}".repeat(usize::from(cols)), fg(244))])
}

/// Where the cursor goes, when not at the end of the last box row.
#[derive(Clone, Copy, Default)]
pub(super) struct At {
    pub x: Option<u16>,
    pub y: Option<u16>,
    pub dx: i16,
}

/// The box as `boxRows` draws it.
#[derive(Clone)]
pub(super) struct Claude {
    pub cols: u16,
    pub lines: Vec<Spans>,
    pub bash: bool,
    pub insert: bool,
    pub label: Option<&'static str>,
    pub ghost: Option<String>,
    pub hint: Option<&'static str>,
    pub footer: Option<&'static str>,
    pub at: At,
}

impl Default for Claude {
    fn default() -> Self {
        Self {
            cols: 120,
            lines: vec![txt("")],
            bash: false,
            insert: false,
            label: None,
            ghost: None,
            hint: None,
            footer: None,
            at: At::default(),
        }
    }
}

/// A box of these plain lines.
pub(super) fn boxed<S: AsRef<str>>(lines: &[S]) -> Claude {
    Claude {
        lines: lines.iter().map(|line| txt(line.as_ref())).collect(),
        ..Claude::default()
    }
}

/// A box of these styled lines.
pub(super) fn boxed_spans(lines: Vec<Spans>) -> Claude {
    Claude {
        lines,
        ..Claude::default()
    }
}

/// An empty box whose ghost text is `ghost`.
pub(super) fn ghost_box(ghost: &str) -> Claude {
    Claude {
        ghost: Some(ghost.to_owned()),
        ..Claude::default()
    }
}

/// The rows and the cursor of a screen, open to change before it is built.
#[derive(Clone)]
pub(super) struct Drawn {
    pub cols: u16,
    pub rows: Vec<Spans>,
    pub cursor: (u16, u16),
}

impl Drawn {
    /// The screen, its rows ending in cells never written.
    pub(super) fn screen(&self) -> Screen {
        self.build(false)
    }

    /// The screen with every row padded with written spaces, as Claude draws it.
    pub(super) fn padded(&self) -> Screen {
        self.build(true)
    }

    fn build(&self, pad: bool) -> Screen {
        let rows = self.rows.iter().map(|spans| {
            let parts: Vec<(&str, Style)> = spans.iter().map(|(t, s)| (t.as_str(), *s)).collect();
            let mut cells = crate::fixture::spans(&parts).cells().to_vec();
            let filler = Cell {
                text: if pad { " " } else { "" }.to_owned(),
                ..Cell::default()
            };
            if cells.len() < usize::from(self.cols) {
                cells.resize(usize::from(self.cols), filler);
            }
            Row::new(cells)
        });
        Screen {
            rows: rows.collect(),
            cursor: Cursor {
                col: self.cursor.0,
                row: self.cursor.1,
                visible: true,
            },
            cols: self.cols,
            alt: false,
        }
    }
}

fn dashes(n: usize) -> String {
    "\u{2500}".repeat(n)
}

impl Claude {
    fn top_rule(&self, edge: Style) -> Spans {
        let cols = usize::from(self.cols);
        let Some(label) = self.label else {
            return styled(&[(&dashes(cols), edge)]);
        };
        let rest = cols.saturating_sub(label.chars().count() + 5).max(2);
        styled(&[
            (&dashes(3), edge),
            (&format!(" {label} "), dim()),
            (&dashes(rest), edge),
        ])
    }

    pub(super) fn drawn(&self) -> Drawn {
        let edge = fg(if self.bash { 211 } else { 244 });
        let cols = usize::from(self.cols);
        let mut lines = self.lines.clone();
        if let (Some(ghost), Some(last)) = (&self.ghost, lines.last_mut()) {
            last.push((ghost.clone(), dim()));
        }
        let glyph = if self.bash { "!\u{a0}" } else { PROMPT };
        let mut rows: Vec<Spans> = Vec::new();
        if let Some(hint) = self.hint {
            rows.push(styled(&[(&format!("  {hint}"), fg(246))]));
        }
        let above = rows.len();
        rows.push(self.top_rule(edge));
        let typed = self.lines.last().map_or(0, |line| {
            line.iter()
                .filter(|(_, s)| !s.dim && s.fg != Color::Index(246))
                .map(|(t, _)| width(t))
                .sum()
        });
        let count = lines.len();
        for (i, line) in lines.into_iter().enumerate() {
            let mut row = txt(if i == 0 { glyph } else { "  " });
            row.extend(line);
            rows.push(row);
        }
        rows.push(styled(&[(&dashes(cols), edge)]));
        rows.push(txt("  acme-api  master"));
        let text = self
            .footer
            .unwrap_or(if self.bash { "! for shell mode" } else { AUTO });
        let mut mode = txt("  ");
        if self.insert {
            mode.push(("-- INSERT --".to_owned(), fg(246)));
            mode.extend(txt(" "));
        }
        mode.push((text.to_owned(), fg(if self.bash { 211 } else { 220 })));
        rows.push(mode);
        let small = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        let end = small(2 + typed).saturating_add_signed(self.at.dx);
        let cursor = (
            self.at.x.unwrap_or(end),
            self.at.y.unwrap_or_else(|| small(above + count)),
        );
        Drawn {
            cols: self.cols,
            rows,
            cursor,
        }
    }

    pub(super) fn screen(&self) -> Screen {
        self.drawn().screen()
    }
}

/// The draft of the box, read as drawn and padded with spaces: both must give one draft.
pub(super) fn read(claude: &Claude) -> Option<Draft> {
    let drawn = claude.drawn();
    let plain = draft(&drawn.screen());
    assert_eq!(draft(&drawn.padded()), plain, "padded to the width");
    plain
}

/// [`read`] of a screen that has a box.
pub(super) fn open(claude: &Claude) -> Draft {
    read(claude).expect("a box")
}

pub(super) fn text_of(claude: &Claude) -> String {
    said(&open(claude))
}

/// The text of a readable draft.
pub(super) fn said(draft: &Draft) -> String {
    match &draft.text {
        DraftText::Text(text) => text.clone(),
        DraftText::Empty => String::new(),
        DraftText::Unreadable(reason) => panic!("unreadable: {reason:?}"),
    }
}

pub(super) fn reason(claude: &Claude) -> Unreadable {
    match open(claude).text {
        DraftText::Unreadable(reason) => reason,
        _ => panic!("readable"),
    }
}

pub(super) fn sig_of(state: &str, mode: &str, text: &str) -> String {
    sig16(format!("{state}\n{mode}\n{text}").as_bytes())
}

/// The whole draft of an unreadable box.
pub(super) fn refused(reason: Unreadable, mode: BoxMode, bottom: usize) -> Draft {
    Draft {
        text: DraftText::Unreadable(reason),
        mode,
        sig: None,
        place: InputBox {
            top: 0,
            bottom,
            tasks: None,
        },
        cursor_at_end: false,
        suggestion: None,
        queued: false,
        ghost: false,
    }
}

/// The whole draft of an empty box at rows 0 to 2.
pub(super) fn empty_box(suggestion: Option<&str>, queued: bool, ghost: bool) -> Draft {
    Draft {
        text: DraftText::Empty,
        mode: BoxMode::Prompt,
        sig: Some(sig_of("empty", "prompt", "")),
        place: InputBox {
            top: 0,
            bottom: 2,
            tasks: None,
        },
        cursor_at_end: true,
        suggestion: suggestion.map(str::to_owned),
        queued,
        ghost,
    }
}
