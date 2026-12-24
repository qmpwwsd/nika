//! What the tests of the modules share: synthetic ids and argv, and one private folder per test.

use std::cell::RefCell;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::out::Out;

/// The session id that every test uses.
pub(crate) const SESSION: &str = "11111111-1111-4111-8111-111111111111";

/// An argv from its words.
pub(crate) fn argv(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

/// The argv that nika builds, with `settings` and `brief`.
pub(crate) fn full(settings: &str, brief: &str) -> Vec<OsString> {
    argv(&[
        "--model",
        "claude-haiku-5-5",
        "--session-id",
        SESSION,
        "--settings",
        settings,
        "--",
        brief,
    ])
}

/// The record of a run, kept in order: the lines of the out-file and the complaints on stderr.
#[derive(Default)]
#[expect(
    clippy::struct_field_names,
    reason = "the lines are what this double is named for"
)]
pub(crate) struct Lines {
    pub(crate) lines: Vec<String>,
    pub(crate) errors: Vec<String>,
    pub(crate) drawn: Vec<u8>,
}

impl Out for Lines {
    fn draw(&mut self, bytes: &[u8]) {
        self.drawn.extend_from_slice(bytes);
    }

    fn line(&mut self, text: &str) -> io::Result<()> {
        self.lines.push(text.to_owned());
        Ok(())
    }

    fn complain(&mut self, why: &str) {
        self.errors.push(why.to_owned());
    }
}

/// A stand-in for stdout that keeps what it is given; clones share the text.
#[derive(Clone, Default)]
pub(crate) struct Echo(Rc<RefCell<Vec<u8>>>);

impl Echo {
    /// Everything written so far.
    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.0.borrow().clone()).unwrap()
    }
}

impl Write for Echo {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A stdout that has been closed: every write fails.
pub(crate) struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

/// A server on a free loopback port that takes one connection, reads the whole request, waits
/// `hold` and answers with `reply`. With `linger` it then keeps the connection open until the
/// client has gone: a client that waits for the close instead of the `Content-Length` bytes gets
/// no reply in time. It returns the request text.
pub(crate) fn serve(reply: &str, hold: Duration, linger: bool) -> (u16, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let reply = reply.to_owned();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&mut stream);
        thread::sleep(hold);
        stream.write_all(reply.as_bytes()).unwrap();
        if linger {
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest);
        }
        request
    });
    (port, handle)
}

/// The request up to its last body byte.
pub(crate) fn read_request(stream: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 512];
    loop {
        let n = stream.read(&mut chunk).unwrap();
        raw.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&raw).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            if body.len() >= length || n == 0 {
                return text;
            }
        } else if n == 0 {
            return text;
        }
    }
}

/// A new folder under the system temp folder, removed with its content on drop. The crate has no
/// other dependency to make one with, and a random name keeps tests apart.
pub(crate) struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// A folder whose name holds the process id, a counter and the clock's nanoseconds.
    pub(crate) fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!("nfc-{}-{n}-{nanos:x}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    /// The folder.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// A folder below it whose name has a space, made on the way.
    pub(crate) fn spaced(&self) -> PathBuf {
        let path = self.path.join("dir with space");
        fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Best effort: a leftover folder under temp is harmless.
        let _ = fs::remove_dir_all(&self.path);
    }
}
