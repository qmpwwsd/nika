//! Synthetic screens for the tests of the readers.

pub(crate) mod drawn;
pub(crate) mod nudge;
pub(crate) mod subagents;
pub(crate) mod tasks;

use crate::screen::{Cell, Color, Cursor, Row, Screen, Style, Wide};
use crate::text::{cell_width, width};

/// The trust dialog of Claude 2.1.357 at 100 columns, with a synthetic folder.
pub(crate) const TRUST: [&str; 11] = [
    "────────────────────────────────────────────────────────────────────────────────────────────────────",
    " Trust this folder?",
    "",
    " /work/demo",
    "",
    " Files here can run code without asking. Learn more",
    "",
    " \u{276f} No, exit",
    "   Yes, I trust this folder",
    "",
    " enter to confirm \u{b7} esc to cancel",
];

/// The same dialog at 30 columns: the folder and the footer are wrapped.
pub(crate) const TRUST_NARROW: [&str; 14] = [
    "──────────────────────────────",
    " Trust this folder?",
    "",
    "  \u{2502} /work/demo/a-rather-long",
    "  \u{2502} -folder-name",
    "",
    " Files here can run code",
    " without asking. Learn more",
    "",
    " \u{276f} No, exit",
    "   Yes, I trust this folder",
    "",
    " enter to confirm \u{b7} esc to",
    " cancel",
];

/// The dialog for external CLAUDE.md imports, as Claude 2.1.358 showed it at 120 columns (seen
/// 2026-12-24). Its blank rows were not recorded; the paths are synthetic.
pub(crate) const IMPORTS: [&str; 12] = [
    "────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────",
    "  Allow external CLAUDE.md file imports?",
    "  This project's CLAUDE.md or .claude/rules imports files outside the current working directory. Never allow this for",
    "  third-party repositories.",
    "  External imports:",
    "    /work/shared/rules/one.md",
    "    /work/shared/rules/two.md",
    "  Important: Only use Claude Code with files you trust. Accessing untrusted files may pose security risks",
    "  https://code.claude.com/docs/en/security",
    "  \u{276f} No, disable external imports",
    "    Yes, allow external imports",
    "  enter to confirm \u{b7} esc to disable",
];

/// Appends the cells of `text`: a wide character takes two, a mark of no width joins the cell
/// before it, or takes a cell of its own at the start of a row.
fn push(cells: &mut Vec<Cell>, text: &str, style: Style) {
    for c in text.chars() {
        let wide = cell_width(c);
        if wide == 0
            && let Some(cell) = cells.iter_mut().rev().find(|cell| cell.wide != Wide::Rest)
        {
            cell.text.push(c);
            continue;
        }
        cells.push(Cell {
            text: c.to_string(),
            style,
            wide: if wide == 2 { Wide::Lead } else { Wide::No },
        });
        if wide == 2 {
            cells.push(Cell {
                style,
                wide: Wide::Rest,
                ..Cell::default()
            });
        }
    }
}

/// The cells of `text` in one style.
pub(crate) fn span(text: &str, style: Style) -> Vec<Cell> {
    let mut cells = Vec::new();
    push(&mut cells, text, style);
    cells
}

/// A row of `text` in the plain style.
pub(crate) fn row(text: &str) -> Row {
    Row::new(span(text, Style::default()))
}

/// A row of several texts, each in its style.
pub(crate) fn spans(parts: &[(&str, Style)]) -> Row {
    let mut cells = Vec::new();
    for &(text, style) in parts {
        push(&mut cells, text, style);
    }
    Row::new(cells)
}

/// A screen whose rows are padded to `cols` with unwritten cells. Without a cursor it sits below
/// every row.
pub(crate) fn screen(cols: u16, rows: Vec<Row>, cursor: Option<(u16, u16)>) -> Screen {
    let rows = rows
        .into_iter()
        .map(|row| {
            let mut cells = row.cells().to_vec();
            if cells.len() < usize::from(cols) {
                cells.resize(usize::from(cols), Cell::default());
            }
            Row::new(cells)
        })
        .collect();
    let (col, row) = cursor.unwrap_or((0, u16::MAX));
    Screen {
        rows,
        cursor: Cursor {
            col,
            row,
            visible: cursor.is_some(),
        },
        cols,
        alt: false,
    }
}

/// A screen of these rows of text in the plain style, 120 columns wide, without a cursor.
pub(crate) fn screen_of<S: AsRef<str>>(rows: &[S]) -> Screen {
    let rows = rows.iter().map(|text| row(text.as_ref())).collect();
    screen(120, rows, None)
}

/// The screen around Claude's input box, as `boxRows` of `test/helpers.js` draws it: top rule,
/// box rows, bottom rule, a status line and the mode line.
pub(crate) struct BoxFixture {
    /// The pane width, which is the width of the rules.
    pub cols: u16,
    /// The visual rows of the box.
    pub lines: Vec<String>,
    /// Dim text after the last box row: the placeholder or a suggestion.
    pub ghost: Option<String>,
    /// Vim insert mode: `-- INSERT --` on the mode line.
    pub insert: bool,
    /// A label in the top rule.
    pub label: Option<String>,
    /// The text of the mode line.
    pub footer: Option<String>,
}

impl Default for BoxFixture {
    fn default() -> Self {
        Self {
            cols: 120,
            lines: vec![String::new()],
            ghost: None,
            insert: false,
            label: None,
            footer: None,
        }
    }
}

/// A foreground colour of the palette.
fn colour(index: u8) -> Style {
    Style {
        fg: Color::Index(index),
        ..Style::default()
    }
}

impl BoxFixture {
    /// The top rule, plain or with the label.
    fn top(&self) -> Row {
        let cols = usize::from(self.cols);
        let dashes = |n| "\u{2500}".repeat(n);
        let Some(label) = &self.label else {
            return spans(&[(&dashes(cols), colour(244))]);
        };
        let rest = cols.saturating_sub(label.chars().count() + 5).max(2);
        let dim = Style {
            dim: true,
            ..Style::default()
        };
        spans(&[
            (&dashes(3), colour(244)),
            (&format!(" {label} "), dim),
            (&dashes(rest), colour(244)),
        ])
    }

    /// The box rows: the prompt glyph on the first, the ghost text after the last.
    fn box_rows(&self) -> impl Iterator<Item = Row> {
        let plain = Style::default();
        let dim = Style { dim: true, ..plain };
        self.lines.iter().enumerate().map(move |(i, line)| {
            let glyph = if i == 0 { "\u{276f}\u{a0}" } else { "  " };
            let ghost = match &self.ghost {
                Some(ghost) if i + 1 == self.lines.len() => ghost.as_str(),
                _ => "",
            };
            spans(&[(glyph, plain), (line, plain), (ghost, dim)])
        })
    }

    /// The mode line.
    fn mode_line(&self) -> Row {
        let plain = Style::default();
        let footer = self
            .footer
            .as_deref()
            .unwrap_or("\u{23f5}\u{23f5} auto mode on (shift+tab to cycle)");
        let (insert, gap) = if self.insert {
            ("-- INSERT --", " ")
        } else {
            ("", "")
        };
        spans(&[
            ("  ", plain),
            (insert, colour(246)),
            (gap, plain),
            (footer, colour(220)),
        ])
    }

    /// The rows, and the cursor as (column, row) right after the text of the last box row.
    pub(crate) fn rows(&self) -> (Vec<Row>, (u16, u16)) {
        let mut rows = vec![self.top()];
        rows.extend(self.box_rows());
        rows.push(spans(&[(
            &"\u{2500}".repeat(usize::from(self.cols)),
            colour(244),
        )]));
        rows.push(row("  acme-api  master"));
        rows.push(self.mode_line());
        let typed = self.lines.last().map_or(0, |line| width(line));
        let cursor = (
            u16::try_from(2 + typed).unwrap_or(u16::MAX),
            u16::try_from(self.lines.len()).unwrap_or(u16::MAX),
        );
        (rows, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::{BoxFixture, row, screen, span};
    use crate::screen::{Color, Style, Wide};

    const NBSP_PROMPT: &str = "\u{276f}\u{a0}";

    fn texts(fixture: &BoxFixture) -> Vec<String> {
        fixture
            .rows()
            .0
            .iter()
            .map(crate::screen::Row::text)
            .collect()
    }

    #[test]
    fn pos_span_gives_each_cell_its_style() {
        let dim = Style {
            dim: true,
            ..Style::default()
        };
        let cells = span("a\u{65e5}", dim);
        assert_eq!(cells.len(), 3);
        assert!(cells.iter().all(|c| c.style == dim));
    }

    #[test]
    fn pos_a_mark_of_no_width_joins_the_cell_before_it() {
        let marked = row("e\u{301}\u{65e5}\u{301}");
        let parts: Vec<(Wide, &str)> = marked
            .cells()
            .iter()
            .map(|c| (c.wide, c.text.as_str()))
            .collect();
        assert_eq!(
            parts,
            [
                (Wide::No, "e\u{301}"),
                (Wide::Lead, "\u{65e5}\u{301}"),
                (Wide::Rest, "")
            ]
        );
        assert_eq!(row("\u{301}").cells().len(), 1);
    }

    #[test]
    fn pos_screen_pads_each_row_and_places_the_cursor() {
        let shown = screen(5, vec![row("ab")], Some((2, 0)));
        assert_eq!(shown.rows[0].cells().len(), 5);
        assert_eq!((shown.cursor.col, shown.cursor.row), (2, 0));
        assert!(shown.cursor.visible);
        assert_eq!((shown.cols, shown.alt), (5, false));
    }

    #[test]
    fn neg_a_screen_without_a_cursor_puts_it_below_every_row() {
        let hidden = screen(5, vec![row("ab")], None);
        assert_eq!(hidden.cursor.row, u16::MAX);
        assert!(!hidden.cursor.visible);
    }

    #[test]
    fn pos_the_default_box_has_rules_a_prompt_and_the_auto_mode_line() {
        let (rows, cursor) = BoxFixture::default().rows();
        let rule = "\u{2500}".repeat(120);
        assert_eq!(
            texts(&BoxFixture::default()),
            [
                rule.as_str(),
                NBSP_PROMPT,
                rule.as_str(),
                "  acme-api  master",
                "  \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)",
            ]
        );
        assert_eq!(cursor, (2, 1));
        assert_eq!(rows[0].cells()[0].style.fg, Color::Index(244));
    }

    #[test]
    fn pos_the_box_options_change_the_screen() {
        let fixture = BoxFixture {
            cols: 40,
            lines: vec!["one".to_owned(), "\u{65e5}".to_owned()],
            ghost: Some("tail".to_owned()),
            insert: true,
            label: Some("demo".to_owned()),
            footer: Some("plan mode on".to_owned()),
        };
        let (rows, cursor) = fixture.rows();
        let shown = texts(&fixture);
        let dashes = "\u{2500}".repeat(31);
        assert_eq!(shown[0], format!("\u{2500}\u{2500}\u{2500} demo {dashes}"));
        assert_eq!(shown[1], "\u{276f}\u{a0}one");
        assert_eq!(shown[2], "  \u{65e5}tail");
        assert_eq!(shown[5], "  -- INSERT -- plan mode on");
        assert_eq!(cursor, (4, 2));
        assert!(rows[2].cells()[4].style.dim);
        assert!(!rows[2].cells()[2].style.dim);
    }
}
