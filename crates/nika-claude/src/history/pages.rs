//! The page of one window: its lines from the end until the page is full.

use nika_kernel::view::PAGE_MAX;

use super::RawPage;
use super::entries::{Full, RawEntry, entries_of_line};

/// The page of `window`, the bytes of a transcript from `start`; `at_end` when they end where the
/// file does. `None` when the window lies inside one line, which is longer than a window.
pub(super) fn window_page(
    window: &[u8],
    start: u64,
    at_end: bool,
    limit: usize,
) -> Option<RawPage> {
    let from = if start == 0 {
        0
    } else {
        window
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(window.len(), |newline| newline + 1)
    };
    if start > 0 && from >= window.len() {
        return None;
    }
    // A last line that `before` cuts is not shown; one the file ends in may still be written.
    let cut_by_before = !at_end && window.last() != Some(&b'\n');
    let mut page = Filling::new(limit);
    for (at, line) in lines_back(window, from).skip(usize::from(cut_by_before)) {
        let offset = start + at as u64;
        if !line.is_empty() && !page.add(offset, line, start == 0) {
            break;
        }
    }
    Some(page.done(start, from))
}

/// Each line of `window` from `from` on, the last first, with its place in the window.
fn lines_back(window: &[u8], from: usize) -> impl Iterator<Item = (usize, &[u8])> {
    let rest = window.get(from..).unwrap_or_default();
    let mut end = rest.len();
    rest.rsplit(|&byte| byte == b'\n').map(move |line| {
        let at = end - line.len();
        end = at.saturating_sub(1);
        (from + at, line)
    })
}

/// A page while its lines are added, the newest first.
struct Filling {
    limit: usize,
    /// The entries of each line taken.
    lines: Vec<Vec<RawEntry>>,
    count: usize,
    bytes: usize,
    /// The offset of the oldest line taken.
    oldest: Option<u64>,
    /// A line before the taken ones has entries.
    more: bool,
    cut: bool,
}

impl Filling {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            lines: Vec::new(),
            count: 0,
            bytes: 0,
            oldest: None,
            more: false,
            cut: false,
        }
    }

    /// Takes the line at `offset` if the page has room for it. `false` ends the page.
    /// `from_start` says that the window starts the file, so only an earlier line with entries
    /// tells that there is a page before this one.
    fn add(&mut self, offset: u64, line: &[u8], from_start: bool) -> bool {
        if self.count >= self.limit {
            if !from_start {
                return false;
            }
            self.more = !entries_of_line(offset, line, PAGE_MAX).entries.is_empty();
            return !self.more;
        }
        let tail = entries_of_line(offset, line, PAGE_MAX - self.bytes);
        // Only the first line of a page is cut to fit; another waits for the next page.
        if tail.full == Some(Full::Bytes) && self.count > 0 {
            self.more = true;
            return false;
        }
        if tail.entries.is_empty() {
            return true;
        }
        self.cut |= tail.full.is_some();
        self.count += tail.entries.len();
        self.bytes += tail.bytes;
        self.oldest = Some(offset);
        self.lines.push(tail.entries);
        // Nothing older goes in after entries were left out to make this line fit.
        self.more = tail.full == Some(Full::Bytes);
        !self.more
    }

    fn done(self, start: u64, from: usize) -> RawPage {
        // With nothing taken the page still moves back: to the first whole line of the window.
        let next = self.oldest.unwrap_or(start + from as u64);
        let exhausted = start == 0 && !self.more;
        RawPage {
            entries: self.lines.into_iter().rev().flatten().collect(),
            next_before: (!exhausted && next > 0).then_some(next),
            cut: self.cut,
        }
    }
}
