//! The diff of two texts by lines: Myers' shortest edit script, with 3 lines of context, as
//! `src/diff.js` of 0.x. A line's end is not part of it, but whether it has one is.

use nika_kernel::view::{DiffHunk, DiffKind, DiffLine};

/// The equal lines shown around a change.
const CONTEXT: usize = 3;
/// The most edits that are looked for. Past them one hunk replaces all.
const MAX_EDITS: usize = 1000;

/// A line without its end, and whether it had none.
type Line<'a> = (&'a str, bool);

/// The changes from `old` to `new`; none when they hold the same lines.
pub(crate) fn diff(old: &str, new: &str) -> Vec<DiffHunk> {
    let (a, b) = (lines(old), lines(new));
    let script = script(&a, &b).unwrap_or_else(|| {
        let removed = std::iter::repeat_n(DiffKind::Removed, a.len());
        removed
            .chain(std::iter::repeat_n(DiffKind::Added, b.len()))
            .collect()
    });
    hunks(&a, &b, &script)
}

fn lines(text: &str) -> Vec<Line<'_>> {
    text.split_inclusive('\n')
        .map(|line| match line.strip_suffix('\n') {
            Some(line) => (line.strip_suffix('\r').unwrap_or(line), false),
            None => (line, true),
        })
        .collect()
}

/// What to do with each line in turn; `None` past [`MAX_EDITS`].
fn script(a: &[Line<'_>], b: &[Line<'_>]) -> Option<Vec<DiffKind>> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let ends = a[head..].iter().rev().zip(b[head..].iter().rev());
    let tail = ends.take_while(|(x, y)| x == y).count();
    let mid = myers(&a[head..a.len() - tail], &b[head..b.len() - tail])?;
    let mut script = vec![DiffKind::Same; head];
    script.extend(mid);
    script.extend(std::iter::repeat_n(DiffKind::Same, tail));
    Some(script)
}

/// Where each diagonal `k = x - y` got to, for `k` from `-d` to `d`, after `d` edits.
struct Reach(Vec<usize>);

impl Reach {
    fn d(&self) -> usize {
        self.0.len() / 2
    }

    fn at(&self, k: isize) -> usize {
        let i = self.d().checked_add_signed(k);
        i.and_then(|i| self.0.get(i)).copied().unwrap_or(0)
    }
}

/// Whether the step to diagonal `k` with `d` edits comes from `k + 1`, which adds a line.
fn adds(before: &Reach, k: isize, d: usize) -> bool {
    let d = d.cast_signed();
    k == -d || (k != d && before.at(k - 1) < before.at(k + 1))
}

/// The shortest edit script from `a` to `b`, forwards, then traced back.
fn myers(a: &[Line<'_>], b: &[Line<'_>]) -> Option<Vec<DiffKind>> {
    let mut trace: Vec<Reach> = Vec::new();
    for d in 0..=(a.len() + b.len()).min(MAX_EDITS) {
        let mut reach = Reach(vec![0; 2 * d + 1]);
        for (i, k) in (-d.cast_signed()..=d.cast_signed()).enumerate().step_by(2) {
            let mut x = match trace.last() {
                None => 0,
                Some(before) if adds(before, k, d) => before.at(k + 1),
                Some(before) => before.at(k - 1) + 1,
            };
            let mut y = x.saturating_add_signed(-k);
            while x < a.len() && y < b.len() && a[x] == b[y] {
                (x, y) = (x + 1, y + 1);
            }
            reach.0[i] = x;
            if x >= a.len() && y >= b.len() {
                return Some(backtrack(&trace, a.len(), b.len()));
            }
        }
        trace.push(reach);
    }
    None
}

/// The script that reached the ends of both texts, `trace` holding every step before the last.
fn backtrack(trace: &[Reach], mut x: usize, mut y: usize) -> Vec<DiffKind> {
    let mut script = Vec::new();
    for (i, before) in trace.iter().enumerate().rev() {
        let d = i + 1;
        let k = x.cast_signed() - y.cast_signed();
        let added = adds(before, k, d);
        let from = if added { k + 1 } else { k - 1 };
        let px = before.at(from);
        let py = px.saturating_add_signed(-from);
        while x > px && y > py {
            script.push(DiffKind::Same);
            (x, y) = (x - 1, y - 1);
        }
        script.push(if added {
            DiffKind::Added
        } else {
            DiffKind::Removed
        });
        (x, y) = (px, py);
    }
    // What is left is the equal start.
    script.extend(std::iter::repeat_n(DiffKind::Same, x.min(y)));
    script.reverse();
    script
}

/// The changes of `script` with their context; changes at most `2 * CONTEXT` lines apart are one
/// hunk.
fn hunks(a: &[Line<'_>], b: &[Line<'_>], script: &[DiffKind]) -> Vec<DiffHunk> {
    let changes: Vec<usize> = (0..script.len())
        .filter(|&i| script[i] != DiffKind::Same)
        .collect();
    let mut hunks = Vec::new();
    // The lines of each text before the row `row`.
    let (mut old, mut new, mut row) = (0, 0, 0);
    for group in changes.chunk_by(|x, y| y - x - 1 <= 2 * CONTEXT) {
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            continue;
        };
        let from = first.saturating_sub(CONTEXT);
        let to = script.len().min(last + CONTEXT + 1);
        // Only equal lines lie between two hunks.
        (old, new, row) = (old + from - row, new + from - row, to);
        let (old_at, new_at) = (old, new);
        let lines = script[from..to]
            .iter()
            .map(|&kind| {
                let (text, no_newline) = if kind == DiffKind::Added {
                    b[new]
                } else {
                    a[old]
                };
                old += usize::from(kind != DiffKind::Added);
                new += usize::from(kind != DiffKind::Removed);
                DiffLine {
                    kind,
                    text: text.to_owned(),
                    no_newline,
                }
            })
            .collect();
        hunks.push(DiffHunk {
            old_start: start(old_at, old),
            new_start: start(new_at, new),
            lines,
        });
    }
    hunks
}

/// The number of the first line of a hunk that runs from `from` to `to` in one text.
fn start(from: usize, to: usize) -> u32 {
    let line = from + usize::from(to > from);
    u32::try_from(line).unwrap_or(u32::MAX)
}
