//! Answers the cursor query that `ConPTY` sends when it starts.
//!
//! `ConPTY` (Windows) writes `ESC [ 6 n`, "where is the cursor?", to the terminal's output when it
//! starts the child, and holds the child back until the host answers on the terminal's input.
//! portable-pty always asks for the cursor (`PSEUDOCONSOLE_INHERIT_CURSOR`), so a host that only
//! reads waits for ever: the child never runs. [`CursorReply`] wraps the reader and answers the
//! first query, once; [`SharedWriter`] is the host's handle to the same input, so that the answer
//! and the host's own writes go to one writer, one `write` call at a time (not one `write_all`).
//!
//! Only the first query is answered. A later one belongs to a program that draws a screen, which
//! a later epic's screen model owns.

use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};

/// `ESC [ 6 n`: the terminal is asked where its cursor is.
const QUERY: &[u8] = b"\x1b[6n";
/// `ESC [ 1 ; 1 R`: the answer, the cursor is at line 1, column 1.
const ANSWER: &[u8] = b"\x1b[1;1R";

/// A reader that passes everything through unchanged and answers the first cursor query on the
/// shared writer, whether the query comes in one read or is split across several.
pub(super) struct CursorReply<R, W> {
    inner: R,
    writer: Arc<Mutex<W>>,
    /// How many bytes of [`QUERY`] the output so far ended with.
    matched: usize,
    /// Whether the query was found: only the first one is answered.
    answered: bool,
}

impl<R, W> CursorReply<R, W> {
    /// Reads from `inner` and answers on `writer`.
    pub(super) const fn new(inner: R, writer: Arc<Mutex<W>>) -> Self {
        Self {
            inner,
            writer,
            matched: 0,
            answered: false,
        }
    }

    /// Takes in `bytes` of the output: whether they complete the query. [`QUERY`] starts with a
    /// byte that appears nowhere else in it, so a byte that does not go on from what matched can
    /// only start a new match.
    fn completes_query(&mut self, bytes: &[u8]) -> bool {
        for &byte in bytes {
            self.matched = if QUERY.get(self.matched) == Some(&byte) {
                self.matched + 1
            } else {
                // The escape byte starts a new match of one byte, any other byte none.
                usize::from(QUERY.first() == Some(&byte))
            };
            if self.matched == QUERY.len() {
                return true;
            }
        }
        false
    }
}

impl<R: Read, W: Write> CursorReply<R, W> {
    /// Writes the answer. A writer that fails, or that a thread panicked in, is the host's
    /// problem to find: reading goes on.
    fn answer(&self) {
        if let Ok(mut writer) = self.writer.lock() {
            let _ = writer.write_all(ANSWER).and_then(|()| writer.flush());
        }
    }
}

impl<R: Read, W: Write> Read for CursorReply<R, W> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        if !self.answered
            && let Some(seen) = buf.get(..read)
            && self.completes_query(seen)
        {
            // Set first: the answer is tried once, whether it lands or not.
            self.answered = true;
            self.answer();
        }
        Ok(read)
    }
}

/// The host's handle to a writer that a [`CursorReply`] writes to as well. Each `write` and each
/// `flush` locks it for that one call, so the answer never lands in the middle of a call. The lock
/// is not held across a whole `write_all`, which is several `write` calls when the writer takes
/// less than it is given: the answer may land between two of them. That is no harm to the one
/// query that is answered (before the program runs, with nothing written yet), and it is why a
/// caller must not count on its bytes being next to each other on the input.
pub(super) struct SharedWriter<W>(Arc<Mutex<W>>);

impl<W> SharedWriter<W> {
    /// A handle to `writer`.
    pub(super) const fn new(writer: Arc<Mutex<W>>) -> Self {
        Self(writer)
    }

    /// The writer, or `BrokenPipe` when a thread panicked while it held it.
    fn lock(&self) -> io::Result<MutexGuard<'_, W>> {
        self.0
            .lock()
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))
    }
}

impl<W: Write> Write for SharedWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.lock()?.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.lock()?.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    /// A reader that gives one chunk of bytes per read, then the end.
    struct Chunks(VecDeque<Vec<u8>>);

    impl Chunks {
        fn of(chunks: &[&[u8]]) -> Self {
            Self(chunks.iter().map(|chunk| chunk.to_vec()).collect())
        }
    }

    impl Read for Chunks {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let Some(chunk) = self.0.pop_front() else {
                return Ok(0);
            };
            buf[..chunk.len()].copy_from_slice(&chunk);
            Ok(chunk.len())
        }
    }

    /// A reader that fails.
    struct Broken;

    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::ConnectionReset.into())
        }
    }

    /// A writer that fails, and counts how often it was asked.
    struct Failing(Arc<Mutex<u32>>);

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            *self.0.lock().unwrap() += 1;
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }

    /// Reads `reader` to its end, a few bytes at a time.
    fn read_all(reader: &mut impl Read) -> Vec<u8> {
        let mut all = Vec::new();
        let mut buf = [0_u8; 64];
        loop {
            let read = reader.read(&mut buf).unwrap();
            if read == 0 {
                return all;
            }
            all.extend_from_slice(&buf[..read]);
        }
    }

    /// What `chunks` read through a [`CursorReply`] gives, and what it wrote to its writer.
    fn through(chunks: &[&[u8]]) -> (Vec<u8>, Vec<u8>) {
        let writer = Arc::new(Mutex::new(Vec::new()));
        let mut reply = CursorReply::new(Chunks::of(chunks), Arc::clone(&writer));
        let output = read_all(&mut reply);
        let written = writer.lock().unwrap().clone();
        (output, written)
    }

    #[test]
    fn pos_the_first_query_is_answered_once() {
        let (_, written) = through(&[b"booting\x1b[6nready"]);

        assert_eq!(written, b"\x1b[1;1R");
    }

    #[test]
    fn pos_the_output_passes_through_unchanged_the_query_included() {
        let (output, _) = through(&[b"a", b"booting\x1b[6nready", b"\r\nz"]);

        assert_eq!(output, b"abooting\x1b[6nready\r\nz");
    }

    #[test]
    fn pos_a_query_split_across_reads_is_answered() {
        let query = b"\x1b[6n";
        for split in 1..query.len() {
            let (output, written) = through(&[b"ab", &query[..split], &query[split..], b"cd"]);
            assert_eq!(written, b"\x1b[1;1R", "split at {split}");
            assert_eq!(output, b"ab\x1b[6ncd", "split at {split}");
        }
        // One byte per read.
        let (_, written) = through(&[b"\x1b", b"[", b"6", b"n"]);
        assert_eq!(written, b"\x1b[1;1R");
    }

    #[test]
    fn pos_an_escape_before_the_query_does_not_hide_it() {
        let (_, written) = through(&[b"\x1b\x1b[6n"]);
        assert_eq!(written, b"\x1b[1;1R");
        let (_, written) = through(&[b"\x1b[", b"\x1b[6n"]);
        assert_eq!(written, b"\x1b[1;1R");
    }

    #[test]
    fn pos_a_later_query_gets_no_answer() {
        let (_, written) = through(&[b"\x1b[6n", b"screen", b"\x1b[6n"]);
        assert_eq!(written, b"\x1b[1;1R");
        let (_, written) = through(&[b"\x1b[6n\x1b[6n"]);
        assert_eq!(written, b"\x1b[1;1R");
    }

    #[test]
    fn neg_no_query_writes_nothing() {
        for text in [
            &b"plain text\r\n"[..],
            b"\x1b[6m",
            b"\x1b[5n",
            b"\x1b[16n",
            b"\x1b6n",
            b"[6n",
            b"\x1b[1;6n",
            b"\x1b[6",
        ] {
            let (output, written) = through(&[text]);
            assert_eq!(written, b"", "{text:?}");
            assert_eq!(output, text, "{text:?}");
        }
        // Nothing at all.
        assert_eq!(through(&[]).1, b"");
    }

    #[test]
    fn neg_a_failing_writer_never_breaks_reading() {
        let attempts = Arc::new(Mutex::new(0));
        let writer = Arc::new(Mutex::new(Failing(Arc::clone(&attempts))));
        let mut reply = CursorReply::new(
            Chunks::of(&[b"a\x1b[6n", b"b\x1b[6n", b"c"]),
            Arc::clone(&writer),
        );

        assert_eq!(read_all(&mut reply), b"a\x1b[6nb\x1b[6nc");
        // The answer was tried once and never again, failed or not.
        assert_eq!(*attempts.lock().unwrap(), 1);
    }

    #[test]
    fn neg_a_writer_that_a_thread_panicked_in_never_breaks_reading() {
        let writer = Arc::new(Mutex::new(Vec::new()));
        poison(&writer);
        let mut reply = CursorReply::new(Chunks::of(&[b"a\x1b[6nb"]), Arc::clone(&writer));

        assert_eq!(read_all(&mut reply), b"a\x1b[6nb");
    }

    #[test]
    fn neg_a_read_error_is_passed_on() {
        let writer = Arc::new(Mutex::new(Vec::new()));
        let mut reply = CursorReply::new(Broken, writer);

        let error = reply.read(&mut [0_u8; 8]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionReset);
    }

    #[test]
    fn pos_the_handle_and_the_answer_go_to_one_writer() {
        let writer = Arc::new(Mutex::new(Vec::new()));
        let mut handle = SharedWriter::new(Arc::clone(&writer));
        let mut reply = CursorReply::new(Chunks::of(&[b"\x1b[6n"]), Arc::clone(&writer));

        handle.write_all(b"one ").unwrap();
        read_all(&mut reply);
        handle.write_all(b" two").unwrap();
        handle.flush().unwrap();

        assert_eq!(*writer.lock().unwrap(), b"one \x1b[1;1R two");
    }

    #[test]
    fn neg_a_handle_to_a_writer_a_thread_panicked_in_is_a_broken_pipe() {
        let writer = Arc::new(Mutex::new(Vec::new()));
        poison(&writer);
        let mut handle = SharedWriter::new(writer);

        assert_eq!(
            handle.write(b"x").unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
        assert_eq!(
            handle.flush().unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
    }

    /// Makes `writer` poisoned: a thread panics while it holds it.
    fn poison(writer: &Arc<Mutex<Vec<u8>>>) {
        let held = Arc::clone(writer);
        let panicked = std::thread::spawn(move || {
            let _guard = held.lock().unwrap();
            panic!("a thread that held the writer panicked, on purpose");
        })
        .join();
        assert!(panicked.is_err());
        assert!(writer.is_poisoned());
    }
}
