//! The whole lines of a file from an offset on, one at a time, up to a budget of bytes.

use nika_platform::private_fs::FsError;
use nika_platform::safe_read::SafeFile;

/// The bytes read at once.
const WINDOW: usize = 1_048_576;
/// The most bytes of a line that is read, its newline included.
const LINE_MAX: u64 = 16_777_216;

/// How far a walk came.
pub(super) struct Walked {
    /// The bytes of the whole lines it passed.
    pub(super) read: u64,
    /// No whole line is left.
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
            if read > 0 && read.saturating_add(line.len) > budget {
                return Ok(Walked { read, done: false });
            }
            if part.ends_with(b"\n") {
                read = read.saturating_add(line.len);
                if line.len <= LINE_MAX {
                    each(&line.bytes);
                }
                line.bytes.clear();
                line.len = 0;
            }
        }
    }
    Ok(Walked { read, done: true })
}
