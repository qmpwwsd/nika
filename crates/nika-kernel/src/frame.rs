//! Length-prefixed frames of the host channel.
//!
//! A frame is a 4-byte big-endian length, then that many bytes (one JSON message). The length
//! is checked against [`MAX_FRAME_BYTES`] before the body is allocated or read, so a peer cannot
//! make the reader buffer more than 1 MiB by sending a large header. Both functions work on any
//! [`Read`] and [`Write`], so the kernel makes no OS call of its own.

use std::fmt;
use std::io::{self, ErrorKind, Read, Write};

/// The most bytes a frame's body may hold: 1 MiB.
pub const MAX_FRAME_BYTES: u32 = 1_048_576;

/// Why a frame was not read or written.
///
/// After [`Io`](Self::Io), or a read that gave [`Truncated`](Self::Truncated) or
/// [`TooLarge`](Self::TooLarge), the stream may stand inside a frame, so its next bytes are not
/// known to be a header: drop it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// The stream ended cleanly, before the first byte of a frame.
    Closed,
    /// The stream ended inside a frame: in its header or before its body was complete.
    Truncated,
    /// The frame is over [`MAX_FRAME_BYTES`]; the number is its length as the header said, or,
    /// for a write, as given (capped at `u32::MAX`).
    TooLarge(u32),
    /// The stream failed.
    Io(ErrorKind),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("connection closed"),
            Self::Truncated => f.write_str("frame cut short"),
            Self::TooLarge(len) => {
                write!(
                    f,
                    "frame of {len} bytes is over the {MAX_FRAME_BYTES} byte limit"
                )
            }
            Self::Io(kind) => write!(f, "i/o error: {kind}"),
        }
    }
}

impl std::error::Error for FrameError {}

impl From<io::Error> for FrameError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.kind())
    }
}

/// Reads the 4 header bytes. `Closed` only when the stream ends before the first of them.
fn read_header<R: Read>(reader: &mut R) -> Result<[u8; 4], FrameError> {
    let mut header = [0_u8; 4];
    let mut filled = 0;
    while filled < header.len() {
        match reader.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Err(FrameError::Closed),
            Ok(0) => return Err(FrameError::Truncated),
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(header)
}

/// Reads one frame and returns its body.
///
/// Exactly the 4 header bytes are consumed before a length over [`MAX_FRAME_BYTES`] is refused:
/// the body is not read.
///
/// # Errors
///
/// [`FrameError::Closed`] when the stream ends before a frame starts, [`FrameError::Truncated`]
/// when it ends inside one, [`FrameError::TooLarge`] when the header names more than
/// [`MAX_FRAME_BYTES`], and [`FrameError::Io`] when the stream fails.
///
/// A stream ends by giving no bytes. A reader that returns an `UnexpectedEof` error inside the
/// header instead gets it back as [`FrameError::Io`]; inside the body it is
/// [`FrameError::Truncated`].
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Vec<u8>, FrameError> {
    let len = u32::from_be_bytes(read_header(reader)?);
    if len > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge(len));
    }
    // `len` is at most 1 MiB, so the buffer is bounded whatever the peer sends.
    let size = usize::try_from(len).map_err(|_| FrameError::TooLarge(len))?;
    let mut body = vec![0_u8; size];
    match reader.read_exact(&mut body) {
        Ok(()) => Ok(body),
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Err(FrameError::Truncated),
        Err(e) => Err(e.into()),
    }
}

/// Writes `body` as one frame and flushes the writer.
///
/// The header and the body go out in one `write_all` call.
///
/// # Errors
///
/// [`FrameError::TooLarge`] (nothing is written) when `body` is over [`MAX_FRAME_BYTES`], and
/// [`FrameError::Io`] when the stream fails.
pub fn write_frame<W: Write>(writer: &mut W, body: &[u8]) -> Result<(), FrameError> {
    let len = u32::try_from(body.len()).unwrap_or(u32::MAX);
    if len > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge(len));
    }
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(body);
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{self, Cursor, ErrorKind, Read, Write};

    use super::*;

    /// A header that says `len`, then `body`.
    fn framed(len: u32, body: &[u8]) -> Vec<u8> {
        let mut bytes = len.to_be_bytes().to_vec();
        bytes.extend_from_slice(body);
        bytes
    }

    /// Hands out at most one byte per `read`, as a slow socket may.
    struct OneByte<R>(R);

    impl<R: Read> Read for OneByte<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let end = buf.len().min(1);
            self.0.read(&mut buf[..end])
        }
    }

    /// Fails once with `Interrupted`, then reads from `inner`.
    struct InterruptedOnce<R> {
        inner: R,
        fired: bool,
    }

    impl<R: Read> Read for InterruptedOnce<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if !self.fired {
                self.fired = true;
                return Err(ErrorKind::Interrupted.into());
            }
            self.inner.read(buf)
        }
    }

    /// Fails every `read` and `write` with `kind`.
    struct Failing(ErrorKind);

    impl Read for Failing {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
    }

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(self.0.into())
        }
    }

    #[test]
    fn pos_frame_roundtrip_big_endian() {
        let mut wire = Vec::new();
        write_frame(&mut wire, b"{}").unwrap();
        assert_eq!(wire, [0, 0, 0, 2, b'{', b'}']);
        assert_eq!(read_frame(&mut Cursor::new(wire)).unwrap(), b"{}");
    }

    #[test]
    fn pos_frame_of_exactly_1_mib() {
        assert_eq!(MAX_FRAME_BYTES, 1_048_576);
        let body = vec![b'x'; 1_048_576];
        let mut wire = Vec::new();
        write_frame(&mut wire, &body).unwrap();
        assert_eq!(wire.len(), 4 + 1_048_576);
        assert_eq!(wire[..4], [0, 0x10, 0, 0]);
        assert_eq!(read_frame(&mut Cursor::new(wire)).unwrap(), body);
    }

    #[test]
    fn pos_empty_frame_roundtrips() {
        let mut wire = Vec::new();
        write_frame(&mut wire, b"").unwrap();
        assert_eq!(wire, [0, 0, 0, 0]);
        assert_eq!(read_frame(&mut Cursor::new(wire)).unwrap(), b"");
    }

    #[test]
    fn pos_frames_follow_each_other_then_the_stream_closes() {
        let mut wire = Vec::new();
        write_frame(&mut wire, b"one").unwrap();
        write_frame(&mut wire, b"two!").unwrap();
        let mut reader = Cursor::new(wire);
        assert_eq!(read_frame(&mut reader).unwrap(), b"one");
        assert_eq!(read_frame(&mut reader).unwrap(), b"two!");
        assert_eq!(read_frame(&mut reader), Err(FrameError::Closed));
    }

    #[test]
    fn pos_a_slow_reader_gives_the_same_frame() {
        let wire = framed(5, b"hello");
        assert_eq!(
            read_frame(&mut OneByte(Cursor::new(wire))).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn pos_an_interrupted_read_is_retried() {
        let mut reader = InterruptedOnce {
            inner: Cursor::new(framed(2, b"{}")),
            fired: false,
        };
        assert_eq!(read_frame(&mut reader).unwrap(), b"{}");
    }

    #[test]
    fn neg_frame_over_1_mib_is_refused_before_the_body() {
        // The header says 1_048_577 and a body follows; only the 4 header bytes are read.
        let mut reader = Cursor::new(framed(1_048_577, b"body that must stay unread"));
        assert_eq!(
            read_frame(&mut reader),
            Err(FrameError::TooLarge(1_048_577))
        );
        assert_eq!(reader.position(), 4);
    }

    #[test]
    fn neg_largest_header_is_refused_without_reading_on() {
        let mut reader = Cursor::new(vec![0xff; 16]);
        assert_eq!(read_frame(&mut reader), Err(FrameError::TooLarge(u32::MAX)));
        assert_eq!(reader.position(), 4);
    }

    #[test]
    fn neg_eof_mid_frame_is_truncated_and_clean_eof_is_closed() {
        let closed = read_frame(&mut Cursor::new(Vec::new()));
        assert_eq!(closed, Err(FrameError::Closed));
        // EOF inside the header, one to three bytes in.
        for len in 1..4 {
            let mut reader = Cursor::new(vec![0; len]);
            assert_eq!(read_frame(&mut reader), Err(FrameError::Truncated), "{len}");
        }
        // EOF inside the body, and a header with no body at all.
        let short = read_frame(&mut Cursor::new(framed(5, b"hel")));
        assert_eq!(short, Err(FrameError::Truncated));
        let none = read_frame(&mut Cursor::new(framed(5, b"")));
        assert_eq!(none, Err(FrameError::Truncated));
    }

    #[test]
    fn neg_write_over_limit_is_refused() {
        let mut wire = Vec::new();
        let body = vec![b'x'; 1_048_577];
        assert_eq!(
            write_frame(&mut wire, &body),
            Err(FrameError::TooLarge(1_048_577))
        );
        assert!(wire.is_empty(), "nothing is written for a refused frame");
    }

    #[test]
    fn neg_io_errors_carry_their_kind() {
        let read = read_frame(&mut Failing(ErrorKind::ConnectionReset));
        assert_eq!(read, Err(FrameError::Io(ErrorKind::ConnectionReset)));
        let write = write_frame(&mut Failing(ErrorKind::BrokenPipe), b"{}");
        assert_eq!(write, Err(FrameError::Io(ErrorKind::BrokenPipe)));
    }

    #[test]
    fn neg_io_error_in_the_body_is_not_a_truncation() {
        struct HeaderThenFail {
            header: Cursor<Vec<u8>>,
        }
        impl Read for HeaderThenFail {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                match self.header.read(buf)? {
                    0 => Err(ErrorKind::TimedOut.into()),
                    n => Ok(n),
                }
            }
        }
        let mut reader = HeaderThenFail {
            header: Cursor::new(framed(3, b"")),
        };
        assert_eq!(
            read_frame(&mut reader),
            Err(FrameError::Io(ErrorKind::TimedOut))
        );
    }

    #[test]
    fn pos_frame_error_text_names_the_cause() {
        assert!(
            FrameError::TooLarge(1_048_577)
                .to_string()
                .contains("1048577")
        );
        assert!(FrameError::Closed.to_string().contains("closed"));
        assert!(FrameError::Truncated.to_string().contains("cut short"));
        let text = FrameError::Io(ErrorKind::BrokenPipe).to_string();
        assert!(text.contains("broken pipe"), "{text}");
    }
}
