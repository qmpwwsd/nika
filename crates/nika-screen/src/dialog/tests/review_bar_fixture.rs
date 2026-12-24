//! Reviews with barred question rows and wrapped answers, at a width of 100 columns.

use super::fixtures::{dim, padded, reason_at, review_of, step_at, strings};
use super::review_fixture::{Review, WARN_OLD};
use crate::dialog::{Pair, Reason, Step};
use crate::fixture::{row, spans};
use crate::screen::{Row, Style};

pub(super) const C: u16 = 100;
pub(super) const Q1: [&str; 2] = [
    "Which colour should the lighthouse lamp use during the first week of the festival,",
    "given that the guide mentions amber twice?",
];
pub(super) const Q2: &str = "How many keepers should stand watch on each night shift?";
pub(super) const Q3: [&str; 3] = [
    "Which flag goes up first when the fog clears over the harbour, and who raises it,",
    "given that the crew rota changes every week and the old signal book is out of date,",
    "so the keepers must agree beforehand?",
];
const WORDS: [&str; 12] = [
    "lantern", "harbour", "keepers", "rota", "signal", "quay", "beacon", "tide", "ferry", "mast",
    "cargo", "dock",
];
pub(super) const FILL: [&str; 14] = [
    "pewter", "thistle", "marigold", "saddle", "kettle", "bramble", "juniper", "lichen", "basalt",
    "heron", "quill", "tundra", "walnut", "sorrel",
];

pub(super) fn bar(text: &str) -> Row {
    spans(&[
        (" ", Style::default()),
        ("\u{2502}", dim()),
        (" ", Style::default()),
        (text, Style::default()),
    ])
}

/// A pair: the question's rows and whether they carry the bar, then the answer's rows.
pub(super) struct Item {
    pub(super) q: Vec<String>,
    pub(super) barred: bool,
    pub(super) a: Vec<String>,
}

pub(super) fn item(q: &[&str], barred: bool, a: &[&str]) -> Item {
    Item {
        q: strings(q),
        barred,
        a: strings(a),
    }
}

fn pair_rows(items: &[Item]) -> Vec<Row> {
    let mut rows = Vec::new();
    for it in items {
        for (j, t) in it.q.iter().enumerate() {
            let lead = if j == 0 { "\u{25cf} " } else { "  " };
            rows.push(if it.barred {
                bar(&format!("{lead}{t}"))
            } else {
                row(&format!(" {lead}{t}"))
            });
        }
        for (j, t) in it.a.iter().enumerate() {
            let lead = if j == 0 { "   \u{2192} " } else { "     " };
            rows.push(row(&format!("{lead}{t}")));
        }
    }
    rows
}

/// The review of these pairs, `cols` wide.
pub(super) fn review_at(
    cols: u16,
    items: &[Item],
    tabs: &[&str],
    answered: &[usize],
    warn: bool,
) -> Vec<Row> {
    let mut parts = Review {
        cols,
        tabs: strings(tabs),
        answered: answered.to_vec(),
        warn: warn.then(|| WARN_OLD.to_owned()),
        pairs: Vec::new(),
        ..Review::default()
    }
    .parts();
    parts.pairs = pair_rows(items);
    padded(parts.rows(), cols)
}

pub(super) fn review(items: &[Item]) -> Vec<Row> {
    review_at(C, items, &["Project", "Tools"], &[0, 1], false)
}

pub(super) fn read_c(rows: Vec<Row>) -> Step {
    step_at(rows, C)
}

pub(super) fn reason_c(rows: Vec<Row>) -> Option<Reason> {
    reason_at(rows, C)
}

pub(super) fn pairs(step: &Step) -> Vec<(String, String)> {
    review_of(step)
        .pairs
        .iter()
        .map(|Pair { question, answer }| (question.clone(), answer.clone()))
        .collect()
}

pub(super) fn both(q: &str, a: &str) -> (String, String) {
    (q.to_owned(), a.to_owned())
}

pub(super) fn items(barred: [bool; 2]) -> [Item; 2] {
    [
        item(&Q1, barred[0], &["amber"]),
        item(&[Q2], barred[1], &["two"]),
    ]
}

/// `rows` with the row `at` replaced.
pub(super) fn swap(rows: &[Row], at: usize, new: Row) -> Vec<Row> {
    let mut out = rows.to_vec();
    out[at] = new;
    out
}

/// The row without its first `n` characters, after `lead`.
pub(super) fn moved(rows: &[Row], at: usize, lead: &str, n: usize) -> Row {
    let text: String = rows[at].text().chars().skip(n).collect();
    row(&format!("{lead}{text}"))
}

/// Made-up words, exactly `n` characters: whole words from `from` on, then a filler word.
pub(super) fn fill_from(words: &[&str], filler: char, n: usize, from: usize) -> String {
    let mut s = String::new();
    for i in from.. {
        let word = words[i % words.len()];
        let next = if s.is_empty() {
            word.to_owned()
        } else {
            format!("{s} {word}")
        };
        if next.len() > n {
            break;
        }
        s = next;
    }
    match n - s.len() {
        0 => s,
        1 => format!("{s}{filler}"),
        gap => format!("{s} {}", filler.to_string().repeat(gap - 1)),
    }
}

pub(super) fn sentence(n: usize, from: usize) -> String {
    fill_from(&WORDS, 'z', n, from)
}
