//! The user's console against real terminals.
//!
//! The terminal of whoever runs these tests is never touched: the test binary starts itself again
//! in a pseudo-terminal it made (or with pipes), and only that helper calls the console. A helper
//! is an ignored test that does nothing unless [`CHILD`] is in its environment, so
//! `cargo test -- --ignored` in a live terminal changes nothing either. A helper tells what it saw
//! through short markers on its terminal, and every wait of the parent is bounded. The Windows
//! tests run only in CI.
//!
//! One file over 400 lines: each helper and the test that reads its markers change together.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use nika_platform::console::{ConsoleInput, RawMode, is_interactive, size};
use nika_platform::pty::{PtyChild, PtyCommand, PtyResizer, PtySize, spawn_pty};

/// The environment name that makes a helper act.
const CHILD: &str = "NIKA_CONSOLE_CHILD";
/// What a helper writes when it is ready, and when it has passed its own checks.
const READY: &str = "CONSOLE-READY;";
const PASSED: &str = "CONSOLE-PASSED;";
/// The longest wait for anything a helper does: a slow CI machine starts a program late.
const WAIT: Duration = Duration::from_secs(30);
/// The longest wait for a resize to reach the program.
const RESIZE: Duration = Duration::from_secs(5);
/// What the parent types: `Ctrl-C`, `Ctrl-Z`, `Ctrl-S`, `Ctrl-]`, Enter, two non-ASCII letters.
const TYPED: &[u8] = b"\x03\x1a\x13\x1d\r\xc3\xa9\xe6\x97\xa5";
/// What the parent types and the helper never reads. Its last letter stands nowhere else in it.
const UNREAD: &[u8] = b"unread";

// ---------------------------------------------------------------------------------------------
// The helpers: this binary run again.

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// Writes `text` to the terminal at once.
fn say(text: &str) {
    let mut out = std::io::stdout();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

/// Reads `count` bytes through `buf_len`-byte reads (fewer if the input ends) and says their hex
/// after `label`.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a read that fails fails the test"
)]
fn echo_hex(input: &mut ConsoleInput, label: &str, count: usize, buf_len: usize) {
    let mut got = Vec::new();
    let mut buf = vec![0_u8; buf_len];
    while got.len() < count {
        let read = input.read(&mut buf).unwrap();
        if read == 0 {
            break;
        }
        got.extend_from_slice(&buf[..read]);
    }
    let hex = got.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    say(&format!("{label}:{hex};"));
}

#[test]
#[ignore = "helper process of the console tests, started by them"]
fn console_child_input() {
    if !is_child() {
        return;
    }
    assert!(is_interactive());
    let raw = RawMode::enter().unwrap();
    say(READY);
    echo_hex(&mut ConsoleInput::new(), "GOT", TYPED.len(), 64);
    drop(raw);
    say(PASSED);
}

#[test]
#[ignore = "helper process of the console tests, started by them"]
fn console_child_restore() {
    if !is_child() {
        return;
    }
    os::prepare();
    let before = os::mode();
    let raw = RawMode::enter().unwrap();
    os::assert_raw(&os::mode());
    drop(raw);
    assert_eq!(os::mode(), before);
    say(PASSED);
}

#[cfg(windows)]
#[test]
#[ignore = "helper process of the console tests, started by them"]
fn console_child_plain_mode() {
    if !is_child() {
        return;
    }
    os::prepare();
    os::clear_private_bits();
    let before = os::mode();
    assert!(!os::has_extended_flags(&before));
    let raw = RawMode::enter().unwrap();
    let during = os::mode();
    os::assert_raw(&during);
    // Raw mode did not take over quick edit, insert mode and auto position.
    assert!(!os::has_extended_flags(&during));
    drop(raw);
    assert_eq!(os::mode(), before);
    say(PASSED);
}

#[test]
#[ignore = "helper process of the console tests, started by them"]
#[allow(clippy::panic, reason = "the panic is what the test is about")]
fn console_child_panic() {
    if !is_child() {
        return;
    }
    os::prepare();
    let before = os::mode();
    let caught = catch_unwind(AssertUnwindSafe(|| {
        let _raw = RawMode::enter().unwrap();
        panic!("a panic while the terminal is raw");
    }));
    assert!(caught.is_err());
    assert_eq!(os::mode(), before);
    // The one raw mode was given back too.
    drop(RawMode::enter().unwrap());
    say(PASSED);
}

#[test]
#[ignore = "helper process of the console tests, started by them"]
fn console_child_twice() {
    if !is_child() {
        return;
    }
    os::prepare();
    let before = os::mode();
    let first = RawMode::enter().unwrap();
    assert!(RawMode::enter().is_err());
    // The refusal restored nothing: the first one still holds.
    os::assert_raw(&os::mode());
    drop(first);
    assert_eq!(os::mode(), before);
    say(PASSED);
}

#[test]
#[ignore = "helper process of the console tests, started by them"]
fn console_child_size() {
    if !is_child() {
        return;
    }
    let first = size().unwrap();
    say(&format!("SIZE {} {};", first.0, first.1));
    let until = Instant::now() + RESIZE;
    let mut now = first;
    while now == first && Instant::now() < until {
        thread::sleep(Duration::from_millis(20));
        now = size().unwrap();
    }
    say(&format!("SIZE {} {};", now.0, now.1));
}

#[test]
#[ignore = "helper process of the console tests, started by them"]
fn console_child_pipe() {
    if !is_child() {
        return;
    }
    assert!(!is_interactive());
    // Twice: a refused `enter` gives its claim back, so the second is refused for the same reason.
    for _ in 0..2 {
        let kind = RawMode::enter().err().map(|error| error.kind());
        assert!(kind.is_some_and(|kind| kind != std::io::ErrorKind::ResourceBusy));
    }
    assert_eq!(size(), None);
}

#[test]
#[ignore = "helper process of the console tests, started by them"]
fn console_child_unread() {
    if !is_child() {
        return;
    }
    let raw = RawMode::enter().unwrap();
    say(READY);
    os::await_unread(UNREAD);
    drop(raw);
    let _raw = RawMode::enter().unwrap();
    say("CONSOLE-NEXT;");
    echo_hex(&mut ConsoleInput::new(), "GOT", 1, 64);
    say(PASSED);
}

#[cfg(windows)]
#[test]
#[ignore = "helper process of the console tests, started by them"]
fn console_child_surrogates() {
    if !is_child() {
        return;
    }
    let _raw = RawMode::enter().unwrap();
    let mut input = ConsoleInput::new();
    say(READY);
    echo_hex(&mut input, "GOT", 4, 64);
    say("CONSOLE-NEXT;");
    echo_hex(&mut input, "SMALL", 4, 3);
    say(PASSED);
}

/// The terminal's settings as the helper's OS tells them.
#[cfg(unix)]
mod os {
    use std::mem::MaybeUninit;
    use std::thread;
    use std::time::{Duration, Instant};

    /// Waits, within [`super::WAIT`], until all of `typed` waits in the terminal, unread.
    #[allow(unsafe_code, reason = "ioctl fills a number this function owns")]
    pub(super) fn await_unread(typed: &[u8]) {
        let until = Instant::now() + super::WAIT;
        let mut waiting: libc::c_int = 0;
        while usize::try_from(waiting).unwrap_or(0) < typed.len() {
            assert!(Instant::now() < until, "the input did not arrive");
            thread::sleep(Duration::from_millis(5));
            // SAFETY: `FIONREAD` writes one `int` to the pointer.
            let result = unsafe { libc::ioctl(0, libc::FIONREAD, &raw mut waiting) };
            assert_eq!(result, 0);
        }
    }

    /// The fields of a `termios`, under its own names.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct Mode {
        iflag: libc::tcflag_t,
        oflag: libc::tcflag_t,
        cflag: libc::tcflag_t,
        lflag: libc::tcflag_t,
        chars: Vec<libc::cc_t>,
    }

    pub(super) fn prepare() {}

    #[allow(unsafe_code, reason = "tcgetattr fills a termios this function owns")]
    pub(super) fn mode() -> Mode {
        let mut termios = MaybeUninit::<libc::termios>::uninit();
        // SAFETY: `tcgetattr` writes one `termios` to the pointer.
        assert_eq!(unsafe { libc::tcgetattr(0, termios.as_mut_ptr()) }, 0);
        // SAFETY: the call succeeded, so all of it is written.
        let termios = unsafe { termios.assume_init() };
        Mode {
            iflag: termios.c_iflag,
            oflag: termios.c_oflag,
            cflag: termios.c_cflag,
            lflag: termios.c_lflag,
            chars: termios.c_cc.to_vec(),
        }
    }

    pub(super) fn assert_raw(mode: &Mode) {
        assert_eq!(mode.lflag & (libc::ICANON | libc::ECHO | libc::ISIG), 0);
        assert_eq!(mode.iflag & (libc::IXON | libc::ICRNL), 0);
    }
}

/// The console's two modes and its output code page.
#[cfg(windows)]
mod os {
    use std::thread;
    use std::time::{Duration, Instant};

    use ::windows::Win32::System::Console::{
        CONSOLE_MODE, ENABLE_AUTO_POSITION, ENABLE_ECHO_INPUT, ENABLE_EXTENDED_FLAGS,
        ENABLE_INSERT_MODE, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT,
        ENABLE_QUICK_EDIT_MODE, ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        GetConsoleMode, GetConsoleOutputCP, GetStdHandle, INPUT_RECORD, KEY_EVENT,
        PeekConsoleInputW, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
        SetConsoleOutputCP,
    };

    /// Waits, within [`super::WAIT`], until the key of the last byte of `typed` waits in the
    /// console's input, unread.
    #[allow(unsafe_code, reason = "console calls on this process's own handle")]
    #[allow(
        clippy::unwrap_used,
        reason = "a test helper: failing is how it reports"
    )]
    pub(super) fn await_unread(typed: &[u8]) {
        let last = typed.last().copied().map(u16::from);
        let until = Instant::now() + super::WAIT;
        loop {
            let mut records = [INPUT_RECORD::default(); 128];
            let mut count = 0_u32;
            // SAFETY: `GetStdHandle` takes a number; the call writes at most as many records as
            // the slice has, and their count to `count`.
            unsafe {
                let input = GetStdHandle(STD_INPUT_HANDLE).unwrap();
                PeekConsoleInputW(input, &mut records, &raw mut count).unwrap();
            }
            let filled = records.iter().take(count as usize);
            let mut keys = filled.filter(|record| u32::from(record.EventType) == KEY_EVENT);
            let arrived = keys.any(|record| {
                // SAFETY: the type says that the record holds a key event.
                let key = unsafe { record.Event.KeyEvent };
                // SAFETY: the wide call fills the wide character of a key event.
                let unit = unsafe { key.uChar.UnicodeChar };
                key.bKeyDown.as_bool() && Some(unit) == last
            });
            if arrived {
                return;
            }
            assert!(Instant::now() < until, "the input did not arrive");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct Mode {
        input: u32,
        output: u32,
        code_page: u32,
    }

    /// Sets a code page that is not UTF-8, so that a restore shows.
    #[allow(unsafe_code, reason = "a console call that takes a number")]
    #[allow(
        clippy::unwrap_used,
        reason = "a test helper: failing is how it reports"
    )]
    pub(super) fn prepare() {
        // SAFETY: `SetConsoleOutputCP` takes a number and no pointer.
        unsafe { SetConsoleOutputCP(437) }.unwrap();
    }

    #[allow(unsafe_code, reason = "console calls on this process's own handles")]
    #[allow(
        clippy::unwrap_used,
        reason = "a test helper: failing is how it reports"
    )]
    fn mode_of(which: STD_HANDLE) -> u32 {
        let mut mode = CONSOLE_MODE::default();
        // SAFETY: `GetStdHandle` takes a number; `GetConsoleMode` writes one `CONSOLE_MODE`.
        unsafe { GetConsoleMode(GetStdHandle(which).unwrap(), &raw mut mode) }.unwrap();
        mode.0
    }

    #[allow(unsafe_code, reason = "a console call with no argument")]
    pub(super) fn mode() -> Mode {
        Mode {
            input: mode_of(STD_INPUT_HANDLE),
            output: mode_of(STD_OUTPUT_HANDLE),
            // SAFETY: `GetConsoleOutputCP` takes nothing.
            code_page: unsafe { GetConsoleOutputCP() },
        }
    }

    /// Sets an input mode without the extended flag. From knowledge, each of the other three bits
    /// would bring it back, so they go too.
    #[allow(unsafe_code, reason = "a console call on this process's own handle")]
    #[allow(
        clippy::unwrap_used,
        reason = "a test helper: failing is how it reports"
    )]
    pub(super) fn clear_private_bits() {
        let private = ENABLE_EXTENDED_FLAGS
            | ENABLE_QUICK_EDIT_MODE
            | ENABLE_INSERT_MODE
            | ENABLE_AUTO_POSITION;
        let mode = CONSOLE_MODE(mode_of(STD_INPUT_HANDLE)) & !private;
        // SAFETY: `GetStdHandle` takes a number; `SetConsoleMode` a handle and a number.
        unsafe { SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE).unwrap(), mode) }.unwrap();
    }

    pub(super) fn has_extended_flags(mode: &Mode) -> bool {
        mode.input & ENABLE_EXTENDED_FLAGS.0 != 0
    }

    pub(super) fn assert_raw(mode: &Mode) {
        let cooked =
            ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT | ENABLE_QUICK_EDIT_MODE;
        assert_eq!(mode.input & cooked.0, 0);
        assert_ne!(mode.input & ENABLE_VIRTUAL_TERMINAL_INPUT.0, 0);
        assert_ne!(mode.output & ENABLE_PROCESSED_OUTPUT.0, 0);
        assert_ne!(mode.output & ENABLE_VIRTUAL_TERMINAL_PROCESSING.0, 0);
        assert_eq!(mode.code_page, 65001);
    }
}

// ---------------------------------------------------------------------------------------------
// The parent's side.

/// A helper in a pseudo-terminal, with what it has shown so far.
struct Helper {
    child: PtyChild,
    writer: Box<dyn Write + Send>,
    chunks: Receiver<Vec<u8>>,
    seen: Vec<u8>,
}

fn helper_args(name: &str) -> [&str; 4] {
    ["--ignored", "--exact", name, "--nocapture"]
}

/// What the helper needs in its environment to start at all, and [`CHILD`].
fn child_env() -> Vec<(OsString, OsString)> {
    let mut env = vec![(OsString::from(CHILD), OsString::from("1"))];
    #[cfg(windows)]
    env.push((
        OsString::from("SystemRoot"),
        std::env::var_os("SystemRoot").unwrap_or_default(),
    ));
    #[cfg(unix)]
    env.push((OsString::from("SHELL"), OsString::from("/bin/sh")));
    env
}

impl Helper {
    #[allow(
        clippy::unwrap_used,
        reason = "a test helper: a child that does not start fails the test"
    )]
    fn start(name: &str) -> Self {
        let command = PtyCommand {
            program: std::env::current_exe().unwrap(),
            args: helper_args(name).into_iter().map(OsString::from).collect(),
            env: child_env(),
            cwd: std::env::temp_dir(),
        };
        let mut child = spawn_pty(&command, PtySize::default()).unwrap();
        let writer = child.take_writer();
        let mut reader = child.take_reader();
        let (tx, chunks) = mpsc::channel();
        thread::spawn(move || {
            let mut buf = [0_u8; 4096];
            while let Ok(read @ 1..) = reader.read(&mut buf) {
                if tx.send(buf[..read].to_vec()).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            writer,
            chunks,
            seen: Vec::new(),
        }
    }

    fn resizer(&self) -> PtyResizer {
        self.child.resizer()
    }

    /// Fails the test unless `needle` shows within [`WAIT`].
    #[track_caller]
    fn expect(&mut self, needle: &str) {
        let until = Instant::now() + WAIT;
        while !self
            .seen
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
        {
            let left = until.saturating_duration_since(Instant::now());
            let chunk = self.chunks.recv_timeout(left);
            assert!(
                chunk.is_ok(),
                "{needle:?} did not show; the terminal showed \"{}\"",
                String::from_utf8_lossy(&self.seen).escape_debug()
            );
            self.seen.extend(chunk.unwrap_or_default());
        }
    }

    #[track_caller]
    #[allow(
        clippy::unwrap_used,
        reason = "a test helper: a write to the helper's terminal that fails fails the test"
    )]
    fn type_bytes(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).unwrap();
        self.writer.flush().unwrap();
    }

    /// Fails the test unless the helper ends with the code 0 within [`WAIT`].
    #[track_caller]
    fn ends_well(self) {
        let mut child = self.child;
        let (tx, ended) = mpsc::channel();
        thread::spawn(move || {
            let code = child.wait().ok().flatten();
            let _ = tx.send(code);
        });
        assert_eq!(ended.recv_timeout(WAIT), Ok(Some(0)));
    }
}

/// Runs a helper that checks itself and says [`PASSED`].
#[track_caller]
fn passes(name: &str) {
    let mut helper = Helper::start(name);
    helper.expect(PASSED);
    helper.ends_well();
}

#[test]
fn pos_raw_input_gives_control_keys_as_bytes() {
    let mut helper = Helper::start("console_child_input");
    helper.expect(READY);
    helper.type_bytes(TYPED);
    helper.expect("GOT:031a131d0dc3a9e697a5;");
    helper.expect(PASSED);
    helper.ends_well();
}

#[test]
fn pos_dropping_raw_mode_restores_what_was() {
    passes("console_child_restore");
}

#[test]
fn pos_a_panic_restores_the_mode() {
    passes("console_child_panic");
}

#[test]
fn neg_input_left_unread_in_raw_mode_is_gone_after_the_drop() {
    let mut helper = Helper::start("console_child_unread");
    helper.expect(READY);
    helper.type_bytes(UNREAD);
    helper.expect("CONSOLE-NEXT;");
    helper.type_bytes(b"z");
    helper.expect("GOT:7a;");
    helper.expect(PASSED);
    helper.ends_well();
}

#[cfg(windows)]
#[test]
fn pos_a_mode_without_extended_flags_stays_without_them() {
    passes("console_child_plain_mode");
}

#[test]
fn neg_a_second_raw_mode_is_refused() {
    passes("console_child_twice");
}

#[test]
fn pos_the_size_follows_the_terminal() {
    let mut helper = Helper::start("console_child_size");
    helper.expect("SIZE 120 40;");
    helper
        .resizer()
        .resize(PtySize { rows: 24, cols: 80 })
        .unwrap();
    helper.expect("SIZE 80 24;");
    helper.ends_well();
}

#[test]
fn neg_a_pipe_is_no_terminal() {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(helper_args("console_child_pipe"))
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The helper writes a few lines, which its pipes hold until it has ended.
    let until = Instant::now() + WAIT;
    while child.try_wait().unwrap().is_none() && Instant::now() < until {
        thread::sleep(Duration::from_millis(20));
    }
    let ended = child.try_wait().unwrap().is_some();
    if !ended {
        child.kill().unwrap();
    }
    let output = child.wait_with_output().unwrap();
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(ended, "the helper did not end: {shown}");
    assert!(output.status.success(), "{shown}");
    // A helper that was not found would also succeed.
    assert!(shown.contains("1 passed"), "{shown}");
}

#[cfg(windows)]
#[test]
fn pos_windows_input_joins_surrogates() {
    let mut helper = Helper::start("console_child_surrogates");
    helper.expect(READY);
    helper.type_bytes("👩".as_bytes());
    helper.expect("GOT:f09f91a9;");
    helper.expect("CONSOLE-NEXT;");
    helper.type_bytes("👩".as_bytes());
    // The 4 bytes come through 3-byte reads; the echo joins them again. It has a label of its
    // own, because `ConPTY` may draw the first one again.
    helper.expect("SMALL:f09f91a9;");
    helper.expect(PASSED);
    helper.ends_well();
}
