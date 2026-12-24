//! The oracle for Claude's line breaks, and the long texts the wrap tests are made of.

use crate::text::{cell_width, width};

/// `n` characters of words that end on a letter.
pub(super) fn sentence(n: usize) -> String {
    let words = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike \
                 november oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu";
    let words: Vec<&str> = words.split_whitespace().collect();
    let mut text = String::new();
    for word in words.iter().cycle() {
        if text.len() >= n {
            break;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word);
    }
    text.truncate(n);
    if text.ends_with(' ') {
        text.pop();
        text.push('x');
    }
    text
}

/// The breaks Claude makes in one hard line: wrap-ansi with `hard: true, trim: false`.
pub(super) fn wrap_model(text: &str, cells: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let used = |rows: &[String]| rows.last().map_or(0, |row| width(row));
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 {
            if used(&rows) >= cells {
                rows.push(String::new());
            }
            rows.last_mut().expect("a row").push(' ');
        }
        let n = width(word);
        if n > cells {
            let left = cells.saturating_sub(used(&rows));
            let later = 1 + (n - left - 1) / cells;
            if (n - 1) / cells < later {
                rows.push(String::new());
            }
            for c in word.chars() {
                if used(&rows) + cell_width(c) > cells {
                    rows.push(String::new());
                }
                rows.last_mut().expect("a row").push(c);
            }
            continue;
        }
        if used(&rows) + n > cells && used(&rows) > 0 && n > 0 {
            rows.push(String::new());
        }
        rows.last_mut().expect("a row").push_str(word);
    }
    rows.iter()
        .map(|row| row.trim_end_matches(' ').to_owned())
        .collect()
}

/// The rows Claude draws: a wrapped row loses its leading spaces.
pub(super) fn wrap(text: &str, cells: usize) -> Vec<String> {
    let rows = wrap_model(text, cells);
    rows.iter()
        .enumerate()
        .map(|(i, row)| {
            if i == 0 {
                row.clone()
            } else {
                row.trim_start_matches(' ').to_owned()
            }
        })
        .collect()
}

/// `n` times `c`.
pub(super) fn run(c: &str, n: usize) -> String {
    c.repeat(n)
}

/// The cells each row takes.
pub(super) fn widths(rows: &[String]) -> Vec<usize> {
    rows.iter().map(|row| width(row)).collect()
}
