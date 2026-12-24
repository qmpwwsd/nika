//! Reads and writes of a channel connection that end by a deadline. Every frame the server writes
//! goes through [`send_within`].

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use nika_kernel::frame::write_frame;
use nika_platform::channel::Conn;
use serde::Serialize;

/// Reads or writes a connection that has until `deadline` in all, however slowly its bytes come
/// or go: each call gets only the time that is left.
pub(crate) struct Until<'a> {
    pub(crate) conn: &'a mut Conn,
    pub(crate) deadline: Instant,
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

/// Writes `message` as one frame within `limit` in all; `false` when it could not be written. The
/// stream may then stand inside a frame: no other frame may be written on it.
pub(crate) fn send_within(conn: &mut Conn, limit: Duration, message: &impl Serialize) -> bool {
    let mut limited = Until {
        conn,
        deadline: Instant::now() + limit,
    };
    serde_json::to_vec(message).is_ok_and(|body| write_frame(&mut limited, &body).is_ok())
}
