//! A line longer than a window: its start is searched back from its end, and it is read whole.

use std::path::Path;
use std::time::SystemTime;

use nika_kernel::view::PAGE_MAX;

use super::entries::entries_of_line;
use super::{HistoryError, HistoryReader, Key, RawPage, Source, WINDOW, modified};

/// The most bytes of a line that is read, its newline included.
pub(super) const LINE_MAX: u64 = 16_777_216;
/// How far back the start of a line is searched.
const SCAN_MAX: u64 = 33_554_432;

/// The most text of a kept page is what a page holds, so the 1 MiB rule of 0.x needs no check.
const _: () = assert!(PAGE_MAX <= 1_048_576);

/// The long line a page was asked in.
pub(super) struct LongLine<'a> {
    pub(super) path: &'a Path,
    /// The page ends here.
    pub(super) end: u64,
    /// When the file was written, as it was before the open.
    pub(super) modified: Option<SystemTime>,
    /// The byte before `end` is a newline.
    pub(super) terminated: bool,
}

impl HistoryReader {
    /// The page of `line`: the kept one, or read now. Only a page of a whole line that was not
    /// cut is kept, and only while the file's time stayed the same. The caller holds the slot
    /// `long`.
    pub(super) fn long_page(
        &self,
        source: &mut Source,
        line: &LongLine<'_>,
    ) -> Result<RawPage, HistoryError> {
        let key = line.modified.map(|modified| Key {
            path: line.path.to_path_buf(),
            end: line.end,
            modified,
        });
        if let Some(key) = &key
            && let Some(page) = self.cache().get(key)
        {
            return Ok(page.clone());
        }
        let cut_by_before = !line.terminated && line.end < source.len();
        #[cfg(test)]
        let page = {
            let probe = std::sync::Arc::clone(&source.probe);
            probe.reading_long(|| read(source, line.end, cut_by_before))?
        };
        #[cfg(not(test))]
        let page = read(source, line.end, cut_by_before)?;
        if let Some(key) = key
            && line.terminated
            && !page.cut
            && modified(line.path) == line.modified
        {
            self.cache().insert(key, page.clone());
        }
        Ok(page)
    }
}

/// The page for the line that ends at `end`. Every answer goes back: to the line's start, or,
/// when that is too far, by [`SCAN_MAX`].
fn read(source: &mut Source, end: u64, cut_by_before: bool) -> Result<RawPage, HistoryError> {
    let none = |next: u64| RawPage {
        entries: Vec::new(),
        next_before: (next > 0).then_some(next),
        cut: false,
    };
    let Some(start) = line_start(source, end)? else {
        return Ok(none(end.saturating_sub(SCAN_MAX)));
    };
    if cut_by_before || end - start > LINE_MAX {
        return Ok(none(start));
    }
    let line = whole_line(source, start, end)?;
    let tail = entries_of_line(start, &line, PAGE_MAX);
    Ok(RawPage {
        entries: tail.entries,
        next_before: (start > 0).then_some(start),
        cut: tail.full.is_some(),
    })
}

/// Where the line that ends at `end` starts, searched back in windows from the byte before its
/// last one; `None` when [`SCAN_MAX`] bytes hold no newline.
fn line_start(source: &mut Source, end: u64) -> Result<Option<u64>, HistoryError> {
    let top = end.saturating_sub(1);
    let floor = top.saturating_sub(SCAN_MAX);
    // `high` goes down by a window each turn.
    let mut high = top;
    while high > floor {
        let low = floor.max(high.saturating_sub(WINDOW as u64));
        let chunk = source.exact(low, usize::try_from(high - low).unwrap_or(WINDOW))?;
        if let Some(newline) = chunk.iter().rposition(|&byte| byte == b'\n') {
            return Ok(Some(low + newline as u64 + 1));
        }
        high = low;
    }
    Ok((floor == 0).then_some(0))
}

/// The bytes from `start` to `end`, when they still are one line: a newline before `start`, and
/// none inside. A file rewritten since the search would give entries wrong ids.
pub(super) fn whole_line(
    source: &mut Source,
    start: u64,
    end: u64,
) -> Result<Vec<u8>, HistoryError> {
    let from = start.saturating_sub(1);
    let len = usize::try_from(end - from).map_err(|_| HistoryError::Unreadable)?;
    let mut bytes = source.exact(from, len)?;
    if start > 0 && bytes.first() != Some(&b'\n') {
        return Err(HistoryError::Unreadable);
    }
    bytes.drain(..usize::from(start > 0));
    let inside = bytes.len().saturating_sub(1);
    if bytes.iter().take(inside).any(|&byte| byte == b'\n') {
        return Err(HistoryError::Unreadable);
    }
    Ok(bytes)
}
