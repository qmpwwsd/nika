//! The reader and the writer over a socket pair in place of a terminal: one end is the terminal,
//! the other the program that holds it. No wait is longer than [`LIMIT`].

use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use super::*;

const LIMIT: Duration = Duration::from_secs(5);
/// How long a call is watched to see that it waits.
const WAITS: Duration = Duration::from_millis(200);

/// The two ends made of one socket of a pair, and the other socket.
fn pair() -> (TerminalReader, TerminalWriter, PipeWriter, UnixStream) {
    let (terminal, program) = UnixStream::pair().unwrap();
    let (reader, writer, closing) = ends(terminal.as_fd()).unwrap();
    (reader, writer, closing, program)
}

/// `work` on a thread of its own, and where its answer comes.
fn start<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx
}

#[test]
fn neg_the_reader_gives_what_is_there_and_then_ends_though_the_terminal_is_held() {
    let (mut reader, _writer, closing, mut program) = pair();
    program.write_all(b"last words").unwrap();
    drop(closing);

    let read = start(move || {
        let mut all = Vec::new();
        reader.read_to_end(&mut all).map(|_| all)
    });

    assert_eq!(read.recv_timeout(LIMIT).unwrap().unwrap(), b"last words");
}

#[test]
fn neg_a_waiting_read_ends_when_the_other_end_of_the_pipe_closes() {
    let (mut reader, _writer, closing, _program) = pair();
    let read = start(move || reader.read(&mut [0; 16]).map_err(|e| e.kind()));
    assert!(read.recv_timeout(WAITS).is_err(), "the read did not wait");

    drop(closing);

    assert_eq!(read.recv_timeout(LIMIT), Ok(Ok(0)));
}

#[test]
fn neg_a_program_that_never_stops_printing_does_not_keep_the_reader() {
    let (mut reader, _writer, closing, mut program) = pair();
    // Ends when the reader's socket is gone, which a failing write says.
    thread::spawn(move || while program.write_all(&[b'y'; 4096]).is_ok() {});
    drop(closing);

    let ended = start(move || {
        let mut buf = [0; 4096];
        let mut total = 0;
        loop {
            match reader.read(&mut buf) {
                Ok(0) => return Ok(total),
                Ok(read) => total += read,
                Err(error) => return Err(error.kind()),
            }
        }
    });

    let total = ended.recv_timeout(LIMIT).unwrap().unwrap();
    assert!(total <= LAST_MAX, "{total}");
}

#[test]
fn neg_the_reader_ends_after_its_last_bytes_though_more_is_there() {
    let (mut reader, _writer, closing, mut program) = pair();
    reader.left = 4;
    program.write_all(b"0123456789").unwrap();
    drop(closing);

    let read = start(move || {
        let mut buf = [0; 4];
        let first = reader.read(&mut buf).map_err(|e| e.kind());
        let second = reader.read(&mut buf).map_err(|e| e.kind());
        (first, second)
    });

    assert_eq!(read.recv_timeout(LIMIT), Ok((Ok(4), Ok(0))));
}

#[test]
fn neg_a_read_takes_no_more_than_is_left_after_the_end() {
    let (mut reader, _writer, closing, mut program) = pair();
    reader.left = 4;
    program.write_all(b"0123456789").unwrap();
    drop(closing);

    let read = start(move || {
        let mut buf = [0; 16];
        let first = reader.read(&mut buf).map_err(|e| e.kind());
        let second = reader.read(&mut buf).map_err(|e| e.kind());
        (first, second)
    });

    assert_eq!(read.recv_timeout(LIMIT), Ok((Ok(4), Ok(0))));
}

#[test]
fn neg_a_read_into_an_empty_buffer_does_not_wait() {
    let (mut reader, _writer, _closing, _program) = pair();

    let read = start(move || reader.read(&mut []).map_err(|e| e.kind()));

    assert_eq!(read.recv_timeout(LIMIT), Ok(Ok(0)));
}

#[test]
fn neg_a_write_of_nothing_does_not_wait_for_a_full_terminal() {
    let (_reader, mut writer, _closing, _program) = pair();
    let full = loop {
        if let Err(error) = writer.terminal.write(&[b'a'; 4096]) {
            break error.kind();
        }
    };
    assert_eq!(full, ErrorKind::WouldBlock);

    let written = start(move || writer.write(&[]).map_err(|e| e.kind()));

    assert_eq!(written.recv_timeout(LIMIT), Ok(Ok(0)));
}

#[test]
fn neg_a_waiting_write_fails_when_the_other_end_of_the_pipe_closes() {
    let (_reader, mut writer, closing, _program) = pair();
    let written = start(move || writer.write_all(&vec![b'a'; 4 << 20]).map_err(|e| e.kind()));
    assert!(
        written.recv_timeout(WAITS).is_err(),
        "the write did not wait"
    );

    drop(closing);

    assert_eq!(written.recv_timeout(LIMIT), Ok(Err(ErrorKind::BrokenPipe)));
}

#[test]
fn pos_bytes_pass_both_ways_and_a_dropped_writer_sends_nothing() {
    let (mut reader, mut writer, _closing, mut program) = pair();
    program.set_read_timeout(Some(LIMIT)).unwrap();
    program.write_all(b"out").unwrap();
    writer.write_all(b"in").unwrap();
    let mut got = [0; 16];

    let read = reader.read(&mut got).unwrap();
    assert_eq!(&got[..read], b"out");
    let read = program.read(&mut got).unwrap();
    assert_eq!(&got[..read], b"in");

    drop(writer);
    program.set_nonblocking(true).unwrap();
    // The reader still holds the terminal, so nothing to read means nothing was sent.
    let after = program.read(&mut got).map_err(|e| e.kind());
    assert_eq!(after, Err(ErrorKind::WouldBlock));
}

/// A real terminal whose program's end is closed: its master says that it is hung up, and still
/// takes bytes until it is full.
#[allow(
    unsafe_code,
    reason = "openpty fills two descriptors that this test then owns"
)]
fn a_hung_terminal() -> OwnedFd {
    let (mut master, mut program) = (0, 0);
    // SAFETY: the two pointers are to integers of this function, and the null pointers ask for no
    // name and for the settings and the size a new terminal has.
    let opened = unsafe {
        libc::openpty(
            &raw mut master,
            &raw mut program,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: openpty succeeded, so both are open descriptors that nothing else owns.
    let (master, program) =
        unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(program)) };
    drop(program);
    master
}

/// The pipe stays open, so only the hang-up of the terminal can end the write.
#[test]
fn neg_a_write_to_a_hung_up_terminal_is_a_broken_pipe() {
    let master = a_hung_terminal();
    let (_reader, mut writer, _closing) = ends(master.as_fd()).unwrap();

    let written = start(move || writer.write(b"typed\r").map_err(|error| error.kind()));

    assert_eq!(written.recv_timeout(LIMIT), Ok(Err(ErrorKind::BrokenPipe)));
}
