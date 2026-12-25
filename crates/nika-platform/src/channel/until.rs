//! Reads and writes of a connection that end by a deadline.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use super::Conn;

/// Reads or writes a connection that has until `deadline` in all, however slowly its bytes come
/// or go: each call gets only the time that is left, and after it every call is `TimedOut`.
///
/// The connection keeps the last time limit that was set, so who uses it afterwards sets their own.
#[derive(Debug)]
pub struct Until<'a> {
    /// The connection that is read and written.
    pub conn: &'a mut Conn,
    /// When the time of the whole is up.
    pub deadline: Instant,
}

impl Until<'_> {
    /// The time that is left; `TimedOut` when there is none.
    fn left(&self) -> io::Result<Duration> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(left)
    }
}

impl Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.conn.set_read_timeout(Some(self.left()?))?;
        self.conn.read(buf)
    }
}

impl Write for Until<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.conn.set_write_timeout(Some(self.left()?))?;
        self.conn.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.conn.flush()
    }
}
