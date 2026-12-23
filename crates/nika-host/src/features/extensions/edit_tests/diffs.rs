//! The diff of a preview, and its size.

use std::time::{Duration, Instant};

use nika_kernel::view::{DiffHunk, DiffKind, PAGE_MAX};
use serde_json::{Value, json};

use super::{Rig, written};
use crate::features::extensions::domain::diff::diff;

/// The lines `from` to `to`, each its number.
fn numbers(from: u32, to: u32) -> String {
    (from..=to).map(|n| n.to_string() + "\n").collect()
}

/// Each line of `hunk` as its mark and its text.
fn marked(hunk: &DiffHunk) -> Vec<String> {
    hunk.lines
        .iter()
        .map(|line| {
            let mark = match line.kind {
                DiffKind::Same => ' ',
                DiffKind::Added => '+',
                DiffKind::Removed => '-',
            };
            format!("{mark}{}", line.text)
        })
        .collect()
}

fn starts(hunks: &[DiffHunk]) -> Vec<(u32, u32)> {
    hunks.iter().map(|h| (h.old_start, h.new_start)).collect()
}

#[test]
fn pos_diffs() {
    let old = numbers(1, 10);
    let hunks = diff(&old, &old.replace("5\n", "five\n"));
    assert_eq!(starts(&hunks), [(2, 2)]);
    let expected = [" 2", " 3", " 4", "-5", "+five", " 6", " 7", " 8"];
    assert_eq!(marked(&hunks[0]), expected);

    let old = numbers(1, 30);
    let change = |a: &str, b: &str| diff(&old, &old.replace(a, "x\n").replace(b, "y\n"));
    assert_eq!(starts(&change("\n3\n", "\n25\n")).len(), 2);
    // Six equal lines between two changes are one hunk, seven are two.
    assert_eq!(change("10\n", "17\n").len(), 1);
    assert_eq!(change("10\n", "18\n").len(), 2);

    assert_eq!(diff("", ""), []);
    assert_eq!(diff("a\nb", "a\nb"), []);
    let added = diff("", "a");
    assert_eq!(starts(&added), [(0, 1)]);
    assert_eq!(marked(&added[0]), ["+a"]);
    assert!(added[0].lines[0].no_newline);
    let removed = diff("a\n", "");
    assert_eq!(starts(&removed), [(1, 0)]);

    // No final newline is kept, and marked on the side that lacks it.
    let hunks = diff("a\nb", "a\nb\n");
    assert_eq!(marked(&hunks[0]), [" a", "-b", "+b"]);
    let ends: Vec<bool> = hunks[0].lines.iter().map(|l| l.no_newline).collect();
    assert_eq!(ends, [false, true, false]);
}

#[test]
fn pos_the_edits_of_a_diff_are_as_few_as_can_be() {
    let old = numbers(1, 10);
    let next = format!("{}1\n", numbers(2, 10));

    let hunks = diff(&old, &next);

    let changed = hunks
        .iter()
        .flat_map(|h| &h.lines)
        .filter(|l| l.kind != DiffKind::Same)
        .count();
    assert_eq!(changed, 2);
}

#[test]
fn pos_past_a_thousand_edits_one_hunk_replaces_all() {
    // 1,000 edits are still looked for: the equal first and last lines stay equal.
    let other = |from: u32, to: u32| format!("same\n{}same\n", numbers(from, to));
    let hunks = diff(&other(1, 500), &other(1_001, 1_500));
    assert!(hunks[0].lines.iter().any(|l| l.kind == DiffKind::Same));

    let started = Instant::now();
    let hunks = diff(&other(1, 501), &other(1_001, 1_500));

    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(starts(&hunks), [(1, 1)]);
    let count = |kind| hunks[0].lines.iter().filter(|l| l.kind == kind).count();
    let counts = (
        count(DiffKind::Removed),
        count(DiffKind::Added),
        count(DiffKind::Same),
    );
    assert_eq!(counts, (503, 502, 0));
}

fn shown(answer: &Value) -> usize {
    let hunks = answer["diff"].as_array().unwrap();
    hunks
        .iter()
        .map(|h| h["lines"].as_array().unwrap().len())
        .sum()
}

#[test]
fn neg_a_diff_larger_than_a_frame_is_cut_and_says_so() {
    let rig = Rig::new();
    let header = "---\ndescription: d\n---\n";
    // Two bytes a line in the file, and both characters take two bytes of JSON.
    let lines = (65_536 - header.len()) / 2;
    let old = format!("{header}{}", "\"\n".repeat(lines));
    let new = format!("{header}{}", "\\\n".repeat(lines));
    rig.put(old.as_bytes());

    let answer = rig.preview(&new).unwrap();

    let size = serde_json::to_vec(&answer).unwrap().len();
    assert!(size <= PAGE_MAX, "{size}");
    assert!(size > PAGE_MAX - 100, "{size} could hold more");
    let total = 2 * (lines + 3);
    let more = usize::try_from(answer["more"].as_u64().unwrap()).unwrap();
    assert!(more > 0);
    assert_eq!(shown(&answer) + more, total);
    assert_eq!(answer["changed"], json!(true));

    // The hash is that of the whole new text.
    let cut_elsewhere = format!("{}x\n", new.strip_suffix("\\\n").unwrap());
    assert_ne!(rig.hash(&cut_elsewhere), answer["hash"].as_str().unwrap());
    let applied = rig.apply(&new, answer["hash"].as_str().unwrap());
    assert_eq!(applied, Ok(written()));
    assert_eq!(rig.on_disk(), new.as_bytes());
}
