//! What the terminal of a program is told: its input and size, its output and its end.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::*;
use crate::features::sessions::domain::terminal::{
    ProgramEnd, TermInput, TermIoError, TermResize, TermSize, TerminalSink,
};
use crate::features::sessions::infra::pty::{DRAIN_MAX, Progress, resize_error, write_error};

/// What a sink was told.
#[derive(Default)]
pub(super) struct Told {
    pub(super) input: Option<Box<dyn TermInput>>,
    pub(super) resize: Option<Box<dyn TermResize>>,
    pub(super) connects: u32,
    pub(super) program: Option<Arc<dyn ProgramEnd>>,
    pub(super) fed: Vec<u8>,
    pub(super) ends: u32,
    /// What a new size got at the end: `Closed` once the program's terminal is dropped.
    pub(super) resize_at_end: Option<Result<(), TermIoError>>,
}

/// A terminal that keeps what it is told, the program's input included: an input that is dropped
/// is the end of the conversation to the program.
#[derive(Default)]
pub(super) struct Sink {
    told: Mutex<Told>,
    /// How long the first output is held in `feed`.
    slow_first: Duration,
}

impl Sink {
    pub(super) fn told(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl TerminalSink for Sink {
    fn connect(&self, input: Box<dyn TermInput>, resize: Box<dyn TermResize>) {
        let mut told = self.told();
        told.connects += 1;
        told.input = Some(input);
        told.resize = Some(resize);
    }

    fn program(&self, end: Arc<dyn ProgramEnd>) {
        self.told().program = Some(end);
    }

    fn feed(&self, bytes: &[u8]) {
        let first = {
            let mut told = self.told();
            let first = told.fed.is_empty();
            told.fed.extend_from_slice(bytes);
            first
        };
        if first {
            thread::sleep(self.slow_first);
        }
    }

    fn end(&self) {
        let mut told = self.told();
        let resized = told.resize.as_mut().map(|r| r.resize(TermSize::DEFAULT));
        told.resize_at_end = resized;
        told.ends += 1;
    }
}

/// Waits until `done` holds of what `sink` was told.
#[cfg(unix)]
fn wait_told(sink: &Sink, done: impl Fn(&Told) -> bool) -> bool {
    let deadline = Instant::now() + LONG;
    loop {
        if done(&sink.told()) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Runs `script` with `sink` as its terminal; the receiver gets the exit code.
#[cfg(unix)]
fn run_on(sink: &Arc<Sink>, script: &str, dir: &TempDir) -> Receiver<Option<i32>> {
    let (tx, rx) = mpsc::channel();
    let terminal = Arc::clone(sink) as Arc<dyn TerminalSink>;
    spawner()
        .spawn(
            &sh(script, dir.path(), &[]),
            id(),
            terminal,
            Box::new(move |code| {
                let _ = tx.send(code);
            }),
        )
        .unwrap();
    rx
}

/// How often `text` is in `bytes`.
#[cfg(unix)]
pub(super) fn count(bytes: &[u8], text: &str) -> usize {
    String::from_utf8_lossy(bytes).matches(text).count()
}

#[test]
#[cfg(unix)]
fn pos_the_terminal_is_connected_once_fed_and_ended_after_the_program() {
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink::default());
    let exit = run_on(&sink, "echo hello; exit 0", &dir);

    assert_eq!(exit.recv_timeout(LONG), Ok(Some(0)));
    assert!(wait_told(&sink, |told| told.ends == 1));
    let told = sink.told();
    assert_eq!(told.connects, 1);
    assert_eq!(count(&told.fed, "hello"), 1);
    assert_eq!(told.resize_at_end, Some(Err(TermIoError::Closed)));
}

#[test]
#[cfg(unix)]
fn neg_an_exit_callback_that_panics_still_ends_the_terminal() {
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink::default());
    let terminal = Arc::clone(&sink) as Arc<dyn TerminalSink>;
    let on_exit = Box::new(|_| panic!("the exit callback"));

    spawner()
        .spawn(&sh("exit 0", dir.path(), &[]), id(), terminal, on_exit)
        .unwrap();

    assert!(wait_told(&sink, |told| told.ends == 1));
    // The program's terminal was dropped first.
    assert_eq!(sink.told().resize_at_end, Some(Err(TermIoError::Closed)));
}

/// How long `wait` takes on a reader that lives on and is, or is not, `feeding`; `None` when it
/// does not return.
fn timed(feeding: bool, wait: fn(&Progress)) -> Option<Duration> {
    let (reader, read) = mpsc::sync_channel(1);
    let progress = Progress {
        read,
        feeding: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(feeding)),
    };
    let (done, returned) = mpsc::channel();
    thread::spawn(move || {
        let started = Instant::now();
        wait(&progress);
        let _ = done.send(started.elapsed());
    });
    let took = returned.recv_timeout(LONG).ok();
    drop(reader);
    took
}

#[test]
fn neg_a_reader_that_holds_bytes_is_not_quiet_until_the_longest_wait() {
    let took = timed(true, Progress::quiet).expect("it returns");
    assert!(took >= DRAIN_MAX, "{took:?}");
}

#[test]
fn neg_a_reader_that_does_not_end_is_waited_for_no_longer_than_the_longest_wait() {
    let took = timed(false, Progress::finished).expect("it returns");
    assert!(took >= DRAIN_MAX, "{took:?}");
}

#[test]
#[cfg(unix)]
fn pos_every_line_of_a_program_that_prints_much_is_fed() {
    let line = "0123456789012345678901234567890123456789012345678901234567890123";
    let script = format!("i=0; while [ $i -lt 3000 ]; do echo {line}; i=$((i+1)); done; exit 0");
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink::default());
    let exit = run_on(&sink, &script, &dir);

    assert_eq!(exit.recv_timeout(LONG), Ok(Some(0)));
    assert!(wait_told(&sink, |told| told.ends == 1));
    assert_eq!(count(&sink.told().fed, line), 3000);
}

#[test]
#[cfg(unix)]
fn pos_what_is_written_to_the_input_reaches_the_program() {
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink::default());
    let exit = run_on(
        &sink,
        "read line; [ \"$line\" = go ] && exit 5; exit 1",
        &dir,
    );
    assert!(wait_told(&sink, |told| told.input.is_some()));

    let written = sink.told().input.as_mut().unwrap().write(b"go\r");

    assert_eq!(written, Ok(()));
    assert_eq!(exit.recv_timeout(LONG), Ok(Some(5)));
}

#[test]
#[cfg(unix)]
fn pos_a_new_size_reaches_the_program() {
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink::default());
    let exit = run_on(&sink, "read line; stty size; exit 0", &dir);
    assert!(wait_told(&sink, |told| told.input.is_some()));
    let size = TermSize::new(100, 30).unwrap();

    let resized = sink.told().resize.as_mut().unwrap().resize(size);
    let written = sink.told().input.as_mut().unwrap().write(b"\r");

    assert_eq!((resized, written), (Ok(()), Ok(())));
    assert_eq!(exit.recv_timeout(LONG), Ok(Some(0)));
    assert!(wait_told(&sink, |told| told.ends == 1));
    assert_eq!(count(&sink.told().fed, "30 100"), 1);
}

#[test]
#[cfg(unix)]
fn neg_a_size_after_the_program_has_ended_is_refused_as_closed() {
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink::default());
    let exit = run_on(&sink, "exit 0", &dir);
    assert_eq!(exit.recv_timeout(LONG), Ok(Some(0)));
    assert!(wait_told(&sink, |told| told.ends == 1));

    let resized = sink
        .told()
        .resize
        .as_mut()
        .unwrap()
        .resize(TermSize::DEFAULT);

    assert_eq!(resized, Err(TermIoError::Closed));
}

#[test]
fn neg_a_size_the_system_refuses_is_not_an_end() {
    let refused = io::Error::other("refused");
    assert_eq!(resize_error(&refused), TermIoError::Full);
    let gone = io::Error::from(io::ErrorKind::NotFound);
    assert_eq!(resize_error(&gone), TermIoError::Closed);
}

#[test]
fn neg_only_a_write_that_would_wait_is_full() {
    for kind in [io::ErrorKind::WouldBlock, io::ErrorKind::TimedOut] {
        assert_eq!(write_error(&io::Error::from(kind)), TermIoError::Full);
    }
    for kind in [io::ErrorKind::BrokenPipe, io::ErrorKind::Other] {
        assert_eq!(write_error(&io::Error::from(kind)), TermIoError::Closed);
    }
}

#[test]
#[cfg(unix)]
fn pos_a_program_whose_child_keeps_the_terminal_is_ended_within_seconds() {
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink::default());
    let started = Instant::now();
    // The shell's child holds the terminal for 8 s and ignores the hang-up.
    let exit = run_on(&sink, "(trap '' HUP; exec sleep 8) & exit 0", &dir);

    assert_eq!(exit.recv_timeout(LONG), Ok(Some(0)));
    assert!(wait_told(&sink, |told| told.ends == 1));
    assert!(started.elapsed() < Duration::from_secs(6));
}

#[test]
#[cfg(unix)]
fn pos_the_output_behind_a_slow_feed_is_fed_before_the_end() {
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink {
        slow_first: Duration::from_millis(300),
        ..Sink::default()
    });
    let exit = run_on(&sink, "echo first; sleep 0.1; echo last; exit 0", &dir);

    assert_eq!(exit.recv_timeout(LONG), Ok(Some(0)));
    assert!(wait_told(&sink, |told| told.ends == 1));
    assert_eq!(count(&sink.told().fed, "last"), 1);
}

#[test]
#[cfg(unix)]
fn neg_a_program_that_is_not_there_leaves_the_terminal_alone() {
    let dir = TempDir::new().unwrap();
    let sink = Arc::new(Sink::default());
    let mut plan = sh("exit 0", dir.path(), &[]);
    plan.program = dir.path().join("no-such-program");
    let terminal = Arc::clone(&sink) as Arc<dyn TerminalSink>;

    let spawned = spawner().spawn(&plan, id(), terminal, Box::new(|_| {}));

    assert_eq!(spawned.unwrap_err(), SpawnError);
    let told = sink.told();
    assert_eq!((told.connects, told.ends), (0, 0));
}
