//! The user's own terminal: raw mode, its size and its input.
//!
//! This is the terminal `nika` runs in (stdin and stdout), not an agent's (`pty`). Raw mode gives
//! every key to the program as bytes, `Ctrl-C` and `Ctrl-Z` included, and is undone when the
//! [`RawMode`] is dropped, also by a panic that unwinds. A process that is killed by a signal does
//! not get to undo it.

use std::io::{self, IsTerminal};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use self::unix as os;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as os;

/// The size of the terminal that stdout is, as `(cols, rows)`; `None` when it is none.
#[must_use]
pub fn size() -> Option<(u16, u16)> {
    os::size()
}

/// Whether stdin and stdout are both a terminal.
#[must_use]
pub fn is_interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// The terminal in raw mode until this is dropped. One at a time.
pub struct RawMode {
    // Dropped in this order: the terminal is restored before the next one may enter.
    _saved: os::Saved,
    _claim: Claim,
}

impl RawMode {
    /// Puts the terminal into raw mode.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::ResourceBusy`] while another [`RawMode`] is held; otherwise what the
    /// system says, for one when stdin is no terminal, or on Windows when stdout is none (Unix
    /// changes the mode of stdin only). Nothing stays changed then.
    pub fn enter() -> io::Result<Self> {
        let claim = Claim::take()?;
        Ok(Self {
            _saved: os::Saved::enter()?,
            _claim: claim,
        })
    }
}

/// That this process holds a [`RawMode`].
struct Claim;

/// Set while a [`Claim`] lives.
static CLAIMED: AtomicBool = AtomicBool::new(false);

impl Claim {
    fn take() -> io::Result<Self> {
        if CLAIMED.swap(true, Ordering::AcqRel) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        Ok(Self)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        CLAIMED.store(false, Ordering::Release);
    }
}

/// Input of a raw terminal as UTF-8 bytes. `Ok(0)` is its end.
#[derive(Default)]
pub struct ConsoleInput {
    inner: os::Input,
}

impl ConsoleInput {
    /// The input of this process's terminal.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Waits for input and gives as much of it as `buf` takes. `Ok(0)` is the end of the input
    /// (also what an empty `buf` gets).
    ///
    /// # Errors
    ///
    /// What the system says when it cannot read.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

/// UTF-16 from the Windows console on its way out as UTF-8.
#[cfg(any(windows, test))]
#[derive(Default)]
struct Utf8Queue {
    /// The first half of a pair whose second half has not come yet.
    high: Option<u16>,
    ready: std::collections::VecDeque<u8>,
}

#[cfg(any(windows, test))]
impl Utf8Queue {
    fn push(&mut self, units: &[u16]) {
        let mut all: Vec<u16> = self.high.take().into_iter().collect();
        all.extend_from_slice(units);
        self.high = all.pop_if(|last| (0xD800..=0xDBFF).contains(last));
        self.ready.extend(String::from_utf16_lossy(&all).bytes());
    }

    /// Fills `buf` from what is ready; 0 when nothing is.
    fn take(&mut self, buf: &mut [u8]) -> usize {
        // A read of bytes that are in memory does not fail.
        io::Read::read(&mut self.ready, buf).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::Utf8Queue;

    fn drain(queue: &mut Utf8Queue, step: usize) -> Vec<u8> {
        let mut got = Vec::new();
        let mut buf = vec![0; step];
        loop {
            let read = queue.take(&mut buf);
            if read == 0 {
                return got;
            }
            got.extend_from_slice(&buf[..read]);
        }
    }

    #[test]
    fn pos_a_pair_split_over_two_reads_is_one_character() {
        let mut queue = Utf8Queue::default();
        queue.push(&[0x61, 0xD83D]);
        assert_eq!(drain(&mut queue, 3), b"a");
        queue.push(&[0xDC69]);
        assert_eq!(drain(&mut queue, 3), "👩".as_bytes());
    }

    #[test]
    fn neg_a_lone_surrogate_becomes_the_replacement_character() {
        let mut queue = Utf8Queue::default();
        queue.push(&[0xD83D]);
        queue.push(&[0x61, 0xDC69]);
        assert_eq!(drain(&mut queue, 64), "\u{FFFD}a\u{FFFD}".as_bytes());
    }
}
