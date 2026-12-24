//! The whole lines of a file from an offset on, one at a time, up to a budget of bytes.

use nika_platform::private_fs::FsError;
use nika_platform::safe_read::SafeFile;

use crate::usage::LINE_MAX;

/// The bytes read at once.
const WINDOW: usize = 1_048_576;

/// How far a walk came.
pub(super) struct Walked {
    /// The bytes it passed: the whole lines, and of a line that is too long what it read.
    pub(super) read: u64,
    /// The bytes it read from the disk, also those it did not pass.
    pub(super) from_disk: u64,
    /// Nothing is left but a line that may still grow to a whole one.
    pub(super) done: bool,
}

/// The line that is being read.
#[derive(Default)]
struct Line {
    /// Its bytes, none of them once it is too long.
    bytes: Vec<u8>,
    len: u64,
}

impl Line {
    fn push(&mut self, part: &[u8]) {
        self.len = self.len.saturating_add(part.len() as u64);
        if self.len > LINE_MAX {
            self.bytes = Vec::new();
        } else {
            self.bytes.extend_from_slice(part);
        }
    }
}

/// Gives `each` the whole lines of `file` from `offset` on, a line over 16 MiB left out. It
/// stops before the line that would pass `budget`, unless that line is the first.
///
/// Of a line over 16 MiB the bytes count as they come, so the walk can stop inside it, and
/// passes them even while it has no newline. The next walk takes the rest for a line of its own:
/// a rest of 16 MiB at most with no newline waits, and each walk reads it again.
pub(super) fn walk(
    file: &mut SafeFile,
    offset: u64,
    budget: u64,
    each: &mut dyn FnMut(&[u8]),
) -> Result<Walked, FsError> {
    let mut read: u64 = 0;
    let mut line = Line::default();
    let mut at = offset;
    // The size at the open: what is written during the walk waits for the next one.
    while at < file.len() {
        let left = usize::try_from(file.len() - at).unwrap_or(WINDOW);
        let window = file.read_at(at, left.min(WINDOW))?;
        if window.is_empty() {
            break;
        }
        at = at.saturating_add(window.len() as u64);
        for part in window.split_inclusive(|&byte| byte == b'\n') {
            line.push(part);
            let too_long = line.len > LINE_MAX;
            let passed = read.saturating_add(line.len);
            if !too_long && read > 0 && passed > budget {
                return Ok(Walked {
                    read,
                    from_disk: at - offset,
                    done: false,
                });
            }
            if part.ends_with(b"\n") {
                read = passed;
                if !too_long {
                    each(&line.bytes);
                }
                line.bytes.clear();
                line.len = 0;
            } else if too_long && passed > budget {
                return Ok(Walked {
                    read: passed,
                    from_disk: at - offset,
                    done: at >= file.len(),
                });
            }
        }
    }
    if line.len > LINE_MAX {
        read = read.saturating_add(line.len);
    }
    Ok(Walked {
        read,
        from_disk: at.saturating_sub(offset),
        done: true,
    })
}
