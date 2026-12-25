//! `nika attach` against fake ends: no test touches the terminal of whoever runs it. The pump
//! runs over in-memory streams; the command runs over a fake host on a real channel.
//!
//! One file over 400 lines: the fakes and the tests that read them change together.

use std::collections::VecDeque;
use std::io::{self, Cursor, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::{read_frame, write_frame};
use nika_kernel::ids::{AgentId, AgentName, AgentToken, ModelId, ProjectKey};
use nika_kernel::proto::{AgentRow, AgentStatus, Answer, StatusData};
use nika_kernel::stream::{Down, IN_MAX, Up};
use nika_platform::channel::{Endpoint, FakeServerCheck, Listener};
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::{Value, from_slice, json, to_value, to_vec};

use super::pump::{self, Ends, Finish, RESTORE, clamp, split_detach};
use super::*;

/// The longest a test waits for anything.
const WAIT: Duration = Duration::from_secs(5);
/// How long a detach may take with a host that does not play along.
const SOON: Duration = Duration::from_secs(2);

const PROJECT: &str = "1111111111111111";
const ELSEWHERE: &str = "2222222222222222";

// ---------------------------------------------------------------------------------------------
// The fakes of the pump.

/// A stream of what its sender gives; it ends when the sender goes.
struct Feed {
    from: Receiver<Vec<u8>>,
    left: VecDeque<u8>,
    /// Told each time everything given so far has been read.
    drained: Option<Sender<()>>,
}

fn feed() -> (Sender<Vec<u8>>, Feed) {
    let (to, from) = mpsc::channel();
    let feed = Feed {
        from,
        left: VecDeque::new(),
        drained: None,
    };
    (to, feed)
}

impl Read for Feed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left.is_empty() {
            let next = self.from.try_recv().or_else(|_| {
                if let Some(drained) = &self.drained {
                    let _ = drained.send(());
                }
                self.from.recv()
            });
            match next {
                Ok(bytes) => self.left.extend(bytes),
                Err(_) => return Ok(0),
            }
        }
        self.left.read(buf)
    }
}

/// Keeps what is written; a clone sees the same bytes.
#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Sink {
    fn bytes(&self) -> Vec<u8> {
        self.0.lock().unwrap().clone()
    }
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A peer that takes nothing.
struct Stuck;

impl Write for Stuck {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        loop {
            thread::park();
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Holds the first write until the gate opens.
struct Gated {
    gate: Option<Receiver<()>>,
    to: Sink,
}

impl Write for Gated {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(gate) = self.gate.take() {
            gate.recv_timeout(WAIT).unwrap();
        }
        self.to.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A host that reads slowly and keeps the typed bytes. One write is one frame.
struct Slow(Sink);

impl Write for Slow {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        thread::sleep(Duration::from_millis(1));
        if let Ok(Up::In { data }) = from_slice(&buf[4..]) {
            self.0.write_all(&data)?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A host that prints without end.
#[derive(Default)]
struct Flood(VecDeque<u8>);

impl Read for Flood {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.0.is_empty() {
            self.0.extend(frame(&out(&[b'x'; 1024])));
        }
        self.0.read(buf)
    }
}

/// A terminal that keeps only its last bytes, and counts all of them.
#[derive(Clone, Default)]
struct Tail {
    last: Sink,
    count: Arc<AtomicUsize>,
}

impl Write for Tail {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.count.fetch_add(buf.len(), Ordering::SeqCst);
        let mut last = self.last.0.lock().unwrap();
        last.extend_from_slice(buf);
        let over = last.len().saturating_sub(4096);
        last.drain(..over);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn frame(down: &Down) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_frame(&mut bytes, &to_vec(down).unwrap()).unwrap();
    bytes
}

fn out(data: &[u8]) -> Down {
    Down::Out {
        data: data.to_vec(),
    }
}

fn end(reason: &str) -> Down {
    Down::End {
        reason: reason.to_owned(),
    }
}

/// The frames the client wrote.
fn ups(sink: &Sink) -> Vec<Up> {
    let mut reader = Cursor::new(sink.bytes());
    let mut frames = Vec::new();
    while let Ok(body) = read_frame(&mut reader) {
        frames.push(from_slice(&body).unwrap());
    }
    frames
}

/// `len` letters that show a lost or a moved byte.
fn letters(len: usize) -> Vec<u8> {
    (b'a'..=b'z').cycle().take(len).collect()
}

/// The typed bytes of those frames.
fn typed(frames: &[Up]) -> Vec<u8> {
    let data = |frame: &Up| match frame {
        Up::In { data } => data.clone(),
        _ => Vec::new(),
    };
    frames.iter().flat_map(data).collect()
}

/// Waits, within [`WAIT`], until `done` says so.
fn until(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "nothing came in time");
        thread::sleep(Duration::from_millis(5));
    }
}

type Size = Box<dyn FnMut() -> Option<(u16, u16)> + Send>;

fn no_size() -> Size {
    Box::new(|| None)
}

/// Runs the pump on a thread of its own and gives its end.
fn start(
    up: impl Write + Send + 'static,
    down: impl Read + Send + 'static,
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    size: Size,
) -> Receiver<Finish> {
    let (to, done) = mpsc::channel();
    thread::spawn(move || {
        let ends = Ends {
            input,
            output,
            size,
        };
        let _ = to.send(pump::run(up, down, ends));
    });
    done
}

/// A pump between a host and a terminal the test drives.
struct Rig {
    down: Sender<Vec<u8>>,
    input: Sender<Vec<u8>>,
    up: Sink,
    screen: Sink,
    done: Receiver<Finish>,
}

fn rig() -> Rig {
    let (down, from_host) = feed();
    let (input, keys) = feed();
    let (up, screen) = (Sink::default(), Sink::default());
    let done = start(up.clone(), from_host, keys, screen.clone(), no_size());
    Rig {
        down,
        input,
        up,
        screen,
        done,
    }
}

/// The restore of a terminal on the main screen: the saved cursor around the reset of the scroll
/// region, and no leave of the alternate screen.
const MAIN_RESTORE: &str = "\x1b7\x1b[r\x1b8\x1b(B\x1b)B\x1b[0m\x1b[0 q\x1b[?1l\x1b>\
                            \x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1005l\
                            \x1b[?1006l\x1b[?2004l\x1b[?2026l\x1b[?25h";

/// The terminal was put back once, at the end, as one on the main screen.
fn restored(screen: &[u8]) {
    restored_with(screen, MAIN_RESTORE);
}

fn restored_with(screen: &[u8], restore: &str) {
    let restore = restore.as_bytes();
    let times = screen.windows(restore.len()).filter(|w| *w == restore);
    assert_eq!(times.count(), 1, "{:?}", String::from_utf8_lossy(screen));
    assert!(screen.ends_with(restore));
}

// ---------------------------------------------------------------------------------------------
// The pump.

#[test]
fn pos_split_detach_sends_what_comes_before() {
    assert_eq!(split_detach(b"ab\x1dcd"), (&b"ab"[..], true));
    assert_eq!(split_detach(b"ab"), (&b"ab"[..], false));
    assert_eq!(split_detach(b"\x1d"), (&b""[..], true));
}

#[test]
fn pos_restore_undoes_the_modes_in_their_order() {
    assert_eq!(
        RESTORE,
        "\x1b[r\x1b(B\x1b)B\x1b[0m\x1b[0 q\x1b[?1l\x1b>\x1b[?1000l\x1b[?1002l\x1b[?1003l\
         \x1b[?1004l\x1b[?1005l\x1b[?1006l\x1b[?2004l\x1b[?2026l\x1b[?25h\x1b[?1049l"
    );
}

#[test]
fn pos_every_end_restores_the_terminal() {
    for (reason, finish) in [
        ("exited", Finish::Exited),
        ("screen-unavailable", Finish::Unavailable),
        ("input-blocked", Finish::InputBlocked),
        ("detached", Finish::Detached),
        ("what", Finish::Lost),
    ] {
        let rig = rig();
        rig.down.send(frame(&out(b"hi\x1b(0"))).unwrap();
        rig.down.send(frame(&end(reason))).unwrap();

        assert_eq!(rig.done.recv_timeout(WAIT), Ok(finish), "{reason}");
        let screen = rig.screen.bytes();
        assert!(screen.starts_with(b"hi\x1b(0"), "{reason}");
        restored(&screen);
    }
    // The connection ends, and an error in the first frame.
    let lost = rig();
    drop(lost.down);
    assert_eq!(lost.done.recv_timeout(WAIT), Ok(Finish::Lost));
    restored(&lost.screen.bytes());
    // The user leaves.
    let left = rig();
    left.input.send(b"\x1d".to_vec()).unwrap();
    assert_eq!(left.done.recv_timeout(WAIT), Ok(Finish::Detached));
    restored(&left.screen.bytes());
}

/// What the terminal got when the agent printed `pieces`, one frame each, and ended.
fn ended_after(pieces: &[&str]) -> String {
    let rig = rig();
    for piece in pieces {
        rig.down.send(frame(&out(piece.as_bytes()))).unwrap();
    }
    rig.down.send(frame(&end("exited"))).unwrap();
    assert_eq!(rig.done.recv_timeout(WAIT), Ok(Finish::Exited));
    String::from_utf8(rig.screen.bytes()).unwrap()
}

/// Whether the terminal was put back as one on the alternate screen, or as one on the main screen.
fn leaves(pieces: &[&str]) -> bool {
    let screen = ended_after(pieces);
    let rest = screen.strip_prefix(&pieces.concat()).unwrap();
    assert!(rest == RESTORE || rest == MAIN_RESTORE, "{rest:?}");
    rest == RESTORE
}

#[test]
fn neg_an_agent_that_left_the_alternate_screen_is_not_left_twice() {
    assert!(!leaves(&[
        "\x1b[?1049h",
        "\x1b[?1049lResume with: demo\r\n"
    ]));
    // The repaint of an inline agent says it too.
    assert!(!leaves(&["\x1b[?1049l\x1b[rhi"]));
}

#[test]
fn pos_an_agent_on_the_alternate_screen_is_left() {
    assert!(leaves(&["\x1b[?1049l", "\x1b[?1049hhi"]));
}

#[test]
fn neg_without_a_switch_the_terminal_is_on_the_main_screen() {
    assert!(!leaves(&["hi"]));
    // Only other modes.
    assert!(!leaves(&["\x1b[?25l\x1b[1049h\x1b[?10490h"]));
}

#[test]
fn neg_a_switch_cut_between_two_reads_is_read_whole() {
    assert!(!leaves(&["\x1b[?1049h\x1b", "[?10", "49", "l"]));
    assert!(leaves(&["\x1b[?1049l\x1b[?104", "9h"]));
}

#[test]
fn neg_a_switch_in_a_list_of_modes_is_read() {
    assert!(!leaves(&["\x1b[?1049h", "\x1b[?1049;25l"]));
    assert!(leaves(&["\x1b[?1049l", "\x1b[?25;;1049h"]));
}

#[test]
fn pos_a_detach_on_the_alternate_screen_leaves_it() {
    let rig = rig();
    rig.down.send(frame(&out(b"\x1b[?1049hhi"))).unwrap();
    until(|| rig.screen.bytes().ends_with(b"hi"));
    rig.input.send(b"\x1d".to_vec()).unwrap();

    assert_eq!(rig.done.recv_timeout(WAIT), Ok(Finish::Detached));
    restored_with(&rig.screen.bytes(), RESTORE);
}

// What the restore does to the screen, on the host's own model of a terminal.

/// What a shell shows when it starts an attach.
const PAGE: &str = "$ cargo build\r\nwarning: one\r\n$ nika attach demo\r\n";

/// The line `nika attach` prints once the terminal is put back.
const CLOSING: &str = "nika: closing line\r\n";

/// What a 40 x 10 terminal shows after [`PAGE`], all that `written` holds and [`CLOSING`].
fn terminal_after(written: &[u8]) -> nika_screen::screen::Screen {
    let mut term = nika_screen::Term::new(nika_screen::screen::Size::new(40, 10).unwrap());
    for bytes in [PAGE.as_bytes(), written, CLOSING.as_bytes()] {
        term.feed(bytes);
    }
    term.screen()
}

/// The rows that hold something, from the top to the last of them.
fn filled(screen: &nika_screen::screen::Screen) -> Vec<String> {
    let mut rows: Vec<String> = screen.texts();
    for row in &mut rows {
        row.truncate(row.trim_end().len());
    }
    while rows.last().is_some_and(String::is_empty) {
        rows.pop();
    }
    rows
}

/// What the attach wrote when the user left once the agent had printed `piece`.
fn detached_after(piece: &str) -> Vec<u8> {
    let rig = rig();
    rig.down.send(frame(&out(piece.as_bytes()))).unwrap();
    until(|| rig.screen.bytes().ends_with(piece.as_bytes()));
    rig.input.send(b"\x1d".to_vec()).unwrap();
    assert_eq!(rig.done.recv_timeout(WAIT), Ok(Finish::Detached));
    rig.screen.bytes()
}

#[test]
fn pos_after_an_agent_ends_on_the_main_screen_every_line_stays() {
    let written = ended_after(&[
        "\x1b[?1049h\x1b[Hagent picture",
        "\x1b[?1049lResume with: demo\r\n",
    ]);

    assert_eq!(
        filled(&terminal_after(written.as_bytes())),
        [
            "$ cargo build",
            "warning: one",
            "$ nika attach demo",
            "Resume with: demo",
            "nika: closing line",
        ]
    );
}

#[test]
fn pos_after_a_detach_from_an_inline_agent_every_line_stays_and_is_plain() {
    // A scroll region, a colour and the line drawing set are on when the user leaves.
    let written = detached_after("\x1b[1;8r\x1b[4;1H\x1b[1;31m\x1b(0last line\r\n");

    let screen = terminal_after(&written);

    assert_eq!(
        filled(&screen),
        [
            "$ cargo build",
            "warning: one",
            "$ nika attach demo",
            "last line",
            "nika: closing line",
        ]
    );
    let closing = screen.rows[4].cells();
    assert_eq!(closing[0].style, nika_screen::screen::Style::default());
    let written = String::from_utf8(written).unwrap();
    assert!(written.contains("\x1b8\x1b(B\x1b)B\x1b[0m"));
}

#[test]
fn pos_after_a_detach_on_the_alternate_screen_the_page_is_back() {
    let written = detached_after("\x1b[?1049h\x1b[2;5r\x1b[Hagent picture");

    assert_eq!(
        filled(&terminal_after(&written)),
        [
            "$ cargo build",
            "warning: one",
            "$ nika attach demo",
            "nika: closing line",
        ]
    );
}

// A thread that panics.

/// A stream that panics at its first read.
struct Panics;

impl Read for Panics {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        panic!("a reader that panics");
    }
}

#[test]
fn neg_a_panic_of_the_input_thread_detaches() {
    let (_down, from_host) = feed();
    let screen = Sink::default();
    let done = start(
        Sink::default(),
        from_host,
        Panics,
        screen.clone(),
        no_size(),
    );

    assert_eq!(done.recv_timeout(SOON), Ok(Finish::Detached));
    restored(&screen.bytes());
}

#[test]
fn neg_a_panic_of_the_receiving_thread_is_a_lost_connection() {
    let (_input, keys) = feed();
    let screen = Sink::default();
    let done = start(Sink::default(), Panics, keys, screen.clone(), no_size());

    assert_eq!(done.recv_timeout(SOON), Ok(Finish::Lost));
    restored(&screen.bytes());
}

#[test]
fn neg_a_frame_that_does_not_parse_is_a_lost_connection() {
    let rig = rig();
    let mut bytes = Vec::new();
    write_frame(&mut bytes, br#"{"k":"what"}"#).unwrap();
    rig.down.send(bytes).unwrap();

    assert_eq!(rig.done.recv_timeout(WAIT), Ok(Finish::Lost));
    restored(&rig.screen.bytes());
}

#[test]
fn neg_ctrl_bracket_ends_an_attach_to_a_host_that_hangs() {
    let (_down, from_host) = feed();
    let (input, keys) = feed();
    let screen = Sink::default();
    let done = start(Stuck, from_host, keys, screen.clone(), no_size());

    input.send(vec![b'a'; 100_000]).unwrap();
    input.send(b"\x1d".to_vec()).unwrap();

    assert_eq!(done.recv_timeout(SOON), Ok(Finish::Detached));
    restored(&screen.bytes());
}

#[test]
fn pos_ctrl_bracket_ends_an_attach_under_a_flood_of_output() {
    let (input, keys) = feed();
    let screen = Tail::default();
    let done = start(
        Sink::default(),
        Flood::default(),
        keys,
        screen.clone(),
        no_size(),
    );
    until(|| screen.count.load(Ordering::SeqCst) > 2 * 1024 * 1024);

    input.send(b"\x1d".to_vec()).unwrap();

    assert_eq!(done.recv_timeout(SOON), Ok(Finish::Detached));
    restored(&screen.last.bytes());
}

#[test]
fn neg_a_slow_host_never_loses_typed_bytes_silently() {
    let text = letters(1024 * 1024);
    let (down, from_host) = feed();
    let (input, keys) = feed();
    let got = Sink::default();
    let done = start(
        Slow(got.clone()),
        from_host,
        keys,
        Sink::default(),
        no_size(),
    );
    for chunk in text.chunks(4096) {
        input.send(chunk.to_vec()).unwrap();
    }

    let mut finish = None;
    until(|| {
        finish = done.try_recv().ok();
        finish.is_some() || got.bytes().len() == text.len()
    });
    if finish.is_none() {
        down.send(frame(&end("exited"))).unwrap();
        finish = done.recv_timeout(WAIT).ok();
    }
    match finish {
        Some(Finish::Exited) => assert!(got.bytes() == text, "bytes were lost"),
        Some(Finish::InputBlocked) => assert!(text.starts_with(&got.bytes())),
        other => panic!("{other:?}"),
    }
}

#[test]
fn neg_a_host_that_takes_no_input_ends_in_input_blocked() {
    let (_down, from_host) = feed();
    let (input, keys) = feed();
    let screen = Sink::default();
    let done = start(Stuck, from_host, keys, screen.clone(), no_size());

    input.send(vec![b'a'; 1024 * 1024]).unwrap();

    assert_eq!(done.recv_timeout(SOON), Ok(Finish::InputBlocked));
    restored(&screen.bytes());
}

#[test]
fn pos_the_end_of_the_console_input_detaches() {
    let rig = rig();
    rig.input.send(b"ab".to_vec()).unwrap();
    drop(rig.input);

    assert_eq!(rig.done.recv_timeout(SOON), Ok(Finish::Detached));
    restored(&rig.screen.bytes());
    let sent = ups(&rig.up);
    assert_eq!(typed(&sent), b"ab");
    assert_eq!(sent.last(), Some(&Up::Detach));
}

#[test]
fn pos_input_goes_out_in_frames_of_the_limit() {
    let text = letters(200_000);
    let (_down, from_host) = feed();
    let (input, mut keys) = feed();
    let (drained, all_read) = mpsc::channel();
    let (open, gate) = mpsc::channel();
    let up = Sink::default();
    input.send(text.clone()).unwrap();
    keys.drained = Some(drained);
    let gated = Gated {
        gate: Some(gate),
        to: up.clone(),
    };
    let done = start(gated, from_host, keys, Sink::default(), no_size());
    all_read.recv_timeout(WAIT).unwrap();
    open.send(()).unwrap();
    drop(input);

    assert_eq!(done.recv_timeout(SOON), Ok(Finish::Detached));
    until(|| ups(&up).last() == Some(&Up::Detach));
    let sent = ups(&up);
    let sizes: Vec<usize> = sent
        .iter()
        .map(|f| typed(std::slice::from_ref(f)).len())
        .collect();
    assert!(sizes.iter().all(|&len| len <= IN_MAX), "{sizes:?}");
    assert!(sizes.contains(&IN_MAX), "{sizes:?}");
    assert!(typed(&sent) == text);
}

#[test]
fn pos_a_changed_size_is_sent_once() {
    let (down, from_host) = feed();
    let (_input, keys) = feed();
    let up = Sink::default();
    let mut sizes = VecDeque::from([(120, 40), (120, 40), (80, 24), (80, 24)]);
    // The end of the program comes once every size has been read.
    let size = Box::new(move || {
        sizes.pop_front().or_else(|| {
            drop(down.send(frame(&end("exited"))));
            Some((80, 24))
        })
    });
    let done = start(up.clone(), from_host, keys, Sink::default(), size);

    assert_eq!(done.recv_timeout(WAIT), Ok(Finish::Exited));
    assert_eq!(ups(&up), [Up::Size { cols: 80, rows: 24 }]);
}

#[test]
fn pos_a_small_terminal_asks_for_the_smallest_size() {
    assert_eq!(clamp(Some((20, 5))), (40, 10));
    assert_eq!(clamp(Some((500, 300))), (400, 200));
    assert_eq!(clamp(None), (120, 40));
}

// ---------------------------------------------------------------------------------------------
// The command, against a fake host.

/// A host in this process that answers each request with the next of `answers`, then says
/// `frames`, and keeps what it was asked.
struct FakeHost {
    endpoint: Endpoint,
    connections: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<Value>>>,
    _folder: TempDir,
}

impl FakeHost {
    fn new(answers: Vec<Answer>, frames: Vec<Down>) -> Self {
        let folder = TempDir::new().unwrap();
        let endpoint = endpoint_in(&folder);
        let listener = Listener::bind(&endpoint).unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (count, heard) = (Arc::clone(&connections), Arc::clone(&asked));
        thread::spawn(move || {
            let mut conn = listener.accept().unwrap().conn;
            count.fetch_add(1, Ordering::SeqCst);
            for answer in answers {
                let request = read_frame(&mut conn).unwrap();
                heard.lock().unwrap().push(from_slice(&request).unwrap());
                write_frame(&mut conn, &to_vec(&answer).unwrap()).unwrap();
            }
            for down in frames {
                conn.write_all(&frame(&down)).unwrap();
            }
            while read_frame(&mut conn).is_ok() {}
        });
        Self {
            endpoint,
            connections,
            asked,
            _folder: folder,
        }
    }

    /// Runs `nika attach name` against this host, on a terminal the test fakes.
    fn attach(&self, name: &str, interactive: bool) -> Attached {
        self.attach_as(name, interactive, None)
    }

    /// [`FakeHost::attach`] of a command that carries the token of an agent: it runs inside one.
    fn attach_as(&self, name: &str, interactive: bool, token: Option<&AgentToken>) -> Attached {
        let screen = Sink::default();
        let raw = Arc::new(AtomicBool::new(false));
        let entered = Arc::clone(&raw);
        let (_input, keys) = feed_that_stays_open();
        let console = Console {
            interactive,
            size: Box::new(|| Some((20, 5))),
            raw: Box::new(move || {
                entered.store(true, Ordering::SeqCst);
                Ok(())
            }),
            input: keys,
            output: screen.clone(),
        };
        let me = current_owner().unwrap();
        let check = FakeServerCheck {
            allowed: vec![std::process::id()],
        };
        let link = Link {
            base: &self.endpoint,
            resolve: &|| self.endpoint.clone(),
            me: &me,
            check: &check,
            start: None,
            start_wait: WAIT,
            reply_wait: WAIT,
            agent_token: token,
        };
        let project = ProjectKey::parse(PROJECT).unwrap();
        let outcome = attach(&link, OsStr::new(name), &project, console);
        Attached {
            outcome,
            screen: screen.bytes(),
            raw: raw.load(Ordering::SeqCst),
        }
    }
}

/// Input whose sender outlives the test: the end of the input would detach.
fn feed_that_stays_open() -> (Sender<Vec<u8>>, Feed) {
    let (input, keys) = feed();
    std::mem::forget(input.clone());
    (input, keys)
}

#[cfg(unix)]
fn endpoint_in(folder: &TempDir) -> Endpoint {
    Endpoint::Unix(folder.path().join("h.sock"))
}

#[cfg(windows)]
fn endpoint_in(folder: &TempDir) -> Endpoint {
    let name = folder.path().file_name().unwrap().to_string_lossy();
    Endpoint::Pipe(format!(r"\\.\pipe\nika-test-attach-{name}"))
}

/// What one run left behind.
struct Attached {
    outcome: Result<(Finish, AgentName), Stop>,
    screen: Vec<u8>,
    raw: bool,
}

impl Attached {
    /// The line and the exit code of a run that did not attach.
    fn refusal(&self) -> (&str, u8) {
        let Err(stop) = &self.outcome else {
            return ("attached", 0);
        };
        let line = match stop {
            Stop::Said(line, _) => line,
            Stop::NoTerminal => NO_TERMINAL,
            Stop::Link(_) => "another failure",
        };
        (line, stop.code())
    }
}

fn ok(id: u32, data: Value) -> Answer {
    Answer::Ok { id, data }
}

fn hello() -> Answer {
    ok(
        1,
        json!({
            "proto": [1, 0],
            "host": {"version": "1.0.0-dev.1", "pid": 4242},
            "caller": {"kind": "user"},
        }),
    )
}

fn refused(code: ErrorCode, reason: Option<&str>, detail: Option<Value>) -> Answer {
    Answer::Err {
        id: 3,
        err: ErrorBody {
            code,
            reason: reason.map(str::to_owned),
            detail,
        },
    }
}

fn row(id: u8, project: &str, name: &str, status: AgentStatus) -> AgentRow {
    AgentRow {
        id: AgentId::from_bytes([id; 8]),
        project: ProjectKey::parse(project).unwrap(),
        name: AgentName::parse(name).unwrap(),
        model: ModelId::parse("claude-haiku-5-5").unwrap(),
        status,
        reason: String::new(),
        since: 1_765_800_000_000,
    }
}

fn status(rows: Vec<AgentRow>) -> Answer {
    ok(2, to_value(StatusData { agents: rows }).unwrap())
}

fn running() -> Answer {
    status(vec![row(0x11, PROJECT, "demo", AgentStatus::Working)])
}

#[test]
fn pos_attach_streams_the_agent_at_a_clamped_size() {
    let host = FakeHost::new(
        vec![hello(), running(), ok(3, json!({}))],
        vec![out(b"picture"), end("exited")],
    );

    let attached = host.attach("demo", true);

    let finished = attached.outcome.as_ref().ok().map(|(finish, _)| *finish);
    assert_eq!(finished, Some(Finish::Exited));
    assert!(attached.screen.starts_with(b"picture"));
    restored(&attached.screen);
    assert!(attached.raw);
    let asked = host.asked.lock().unwrap().clone();
    assert_eq!(asked[2]["op"], "session.attach");
    assert_eq!(
        asked[2]["args"],
        json!({"agent": "1111111111111111", "cols": 40, "rows": 10})
    );
}

#[test]
fn neg_no_terminal_is_refused_before_the_host_is_asked() {
    let host = FakeHost::new(Vec::new(), Vec::new());

    let attached = host.attach("demo", false);

    assert_eq!(attached.refusal(), ("nika attach needs a terminal", 3));
    assert_eq!(host.connections.load(Ordering::SeqCst), 0);
    assert!(!attached.raw && attached.screen.is_empty());
}

#[test]
fn neg_a_name_that_is_no_agent_name_is_refused() {
    for name in ["../x", ""] {
        let host = FakeHost::new(Vec::new(), Vec::new());

        let attached = host.attach(name, true);

        let line = "that is no agent name: use lowercase letters, digits and `-`";
        assert_eq!(attached.refusal(), (line, 3), "{name:?}");
        assert_eq!(host.connections.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn neg_an_ended_agent_of_the_name_is_not_attached() {
    let project = ProjectKey::parse(PROJECT).unwrap();
    let name = AgentName::parse("demo").unwrap();
    let mut rows = vec![
        row(1, PROJECT, "demo", AgentStatus::Ended),
        row(2, PROJECT, "demo", AgentStatus::Failed),
        row(3, ELSEWHERE, "demo", AgentStatus::Working),
        row(4, PROJECT, "other", AgentStatus::Working),
    ];
    assert_eq!(live(&rows, &project, &name), None);

    let host = FakeHost::new(vec![hello(), status(rows.clone())], Vec::new());
    let attached = host.attach("demo", true);
    let line = "no running agent demo in this project: run nika status";
    assert_eq!(attached.refusal(), (line, 3));
    assert!(!attached.raw && attached.screen.is_empty());

    rows.push(row(5, PROJECT, "demo", AgentStatus::Waiting));
    assert_eq!(
        live(&rows, &project, &name),
        Some(AgentId::from_bytes([5; 8]))
    );
}

#[test]
fn neg_inside_an_agent_another_agent_is_refused_and_not_said_to_be_missing() {
    let token = AgentToken::parse(&"ab".repeat(32)).unwrap();
    // The host shows an agent only its own row.
    let own = status(vec![row(1, PROJECT, "inner", AgentStatus::Working)]);
    let host = FakeHost::new(vec![hello(), own], Vec::new());

    let attached = host.attach_as("demo", true, Some(&token));

    let line = "the host refused: attach from your own terminal, not from inside an agent";
    assert_eq!(attached.refusal(), (line, 3));
    assert!(!attached.raw && attached.screen.is_empty());
}

#[test]
fn neg_a_refusal_at_the_start_never_touches_the_terminal() {
    let gone = "no running agent demo in this project: run nika status";
    let limit = |scope: &str, max: u32| {
        let detail = json!({"scope": scope, "max": max});
        refused(ErrorCode::Conflict, Some("limit"), Some(detail))
    };
    for (answer, line, code) in [
        (limit("viewers", 8), "demo already has 8 open views", 3),
        (
            limit("streams", 16),
            "the host already shows 16 terminals: close one first",
            3,
        ),
        (refused(ErrorCode::Conflict, Some("ended"), None), gone, 3),
        (refused(ErrorCode::NotFound, None, None), gone, 3),
        (
            refused(ErrorCode::Unavailable, None, None),
            "the host cannot show the screen of demo; the agent goes on",
            1,
        ),
        (
            refused(ErrorCode::Forbidden, None, None),
            "the host refused: attach from your own terminal, not from inside an agent",
            3,
        ),
        // Any other error is reported as the host said it.
        (
            refused(ErrorCode::Internal, None, None),
            "another failure",
            1,
        ),
        (limit("zap", 8), "another failure", 3),
    ] {
        let host = FakeHost::new(vec![hello(), running(), answer], Vec::new());

        let attached = host.attach("demo", true);

        assert_eq!(attached.refusal(), (line, code));
        assert!(!attached.raw && attached.screen.is_empty(), "{line}");
    }
}

#[test]
fn pos_every_end_has_its_line_and_code() {
    let name = AgentName::parse("demo").unwrap();
    for (finish, line, code) in [
        (Finish::Detached, "detached from demo", 0),
        (Finish::Exited, "demo has ended", 0),
        (
            Finish::Unavailable,
            "the host can no longer show the screen of demo; the agent goes on",
            1,
        ),
        (
            Finish::InputBlocked,
            "demo does not read its input; detached, the agent goes on",
            1,
        ),
        (Finish::Lost, "the connection to the nika host is gone", 1),
    ] {
        assert_eq!(said(finish, &name), (line.to_owned(), code));
    }
}
