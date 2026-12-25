//! The screen side of a terminal: fresh and last facts, a parser that panics or hangs, and what
//! reaches no text. The program's side is in `ports`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::state::{Model, Shared};
use super::*;
use crate::features::sessions::app::Sessions;
use crate::features::sessions::domain::terminal::fake::{
    FakeInput, FakeResize, FakeScreen, PortRecord, read,
};
use crate::features::sessions::domain::terminal::{Output, ScreenFacts, TermSize};
use crate::shared::caller::Caller;
use crate::shared::clock::SystemClock;

mod claims;
mod guards;
mod pace;
mod ports;
mod queues;
mod reading;

/// The longest any condition is waited for.
pub(in crate::features::sessions::app) const WAIT: Duration = Duration::from_secs(5);

fn id(byte: u8) -> AgentId {
    AgentId::from_bytes([byte; 8])
}

pub(in crate::features::sessions::app) fn start(screen: FakeScreen, waits: Waits) -> Arc<Terminal> {
    // Claims apply at once; the pace has its own tests.
    let waits = Waits {
        size_every: Duration::ZERO,
        ..waits
    };
    Terminal::start(&id(0x11), Box::new(screen), waits).unwrap()
}

/// A hang limit of 50 ms.
pub(in crate::features::sessions::app) fn short_hang() -> Waits {
    Waits {
        hang: Duration::from_millis(50),
        ..Waits::default()
    }
}

pub(in crate::features::sessions::app) fn record_of_ports() -> Arc<Mutex<PortRecord>> {
    Arc::default()
}

/// Looks until `condition` holds, for [`WAIT`] at most.
pub(in crate::features::sessions::app) fn until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        assert!(Instant::now() < deadline, "not within 5 s: {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Runs `call` on a thread of its own, so that a call that never returns fails the test.
pub(in crate::features::sessions::app) fn in_time<T: Send + 'static>(
    call: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (done, answer) = mpsc::channel();
    thread::spawn(move || done.send(call()));
    answer.recv_timeout(WAIT).expect("the call returns")
}

fn fresh(terminal: &Arc<Terminal>) -> Result<ScreenFacts, Unavailable> {
    let terminal = Arc::clone(terminal);
    in_time(move || facts_of(&terminal))
}

/// What a fresh reading says of `terminal`.
fn facts_of(terminal: &Terminal) -> Result<ScreenFacts, Unavailable> {
    terminal.fresh().map(|reading| reading.facts())
}

/// What the newest reading says.
fn last_of(terminal: &Terminal) -> Option<ScreenFacts> {
    terminal.last().map(|reading| reading.facts())
}

pub(in crate::features::sessions::app) fn feed(terminal: &Arc<Terminal>, bytes: Vec<u8>) {
    let terminal = Arc::clone(terminal);
    in_time(move || terminal.feed(&bytes));
}

#[test]
fn pos_a_fresh_reading_waits_for_quiet_output() {
    let screen = FakeScreen::default();
    let record = screen.record();
    // A quiet time that no sleep of the feeder reaches on a loaded machine.
    let waits = Waits {
        quiet: Duration::from_millis(500),
        quiet_max: Duration::from_secs(60),
        ..Waits::default()
    };
    let terminal = start(screen, waits);
    terminal.feed(b".");
    let feeder = {
        let terminal = Arc::clone(&terminal);
        thread::spawn(move || {
            for _ in 0..9 {
                thread::sleep(Duration::from_millis(10));
                terminal.feed(b".");
            }
            thread::sleep(Duration::from_millis(10));
            let last = Instant::now();
            terminal.feed(b"?");
            last
        })
    };

    let facts = fresh(&terminal);
    let answered = Instant::now();
    let last = feeder.join().unwrap();

    assert_eq!(facts, Ok(ScreenFacts { needs_you: true }));
    assert!(read(&record).fed.ends_with(b"?"));
    assert!(answered.duration_since(last) >= waits.quiet);
    terminal.end();
}

#[test]
fn neg_output_that_never_rests_is_read_after_the_limit() {
    // Quiet is never reached, however late a loaded machine feeds: only the limit answers.
    let waits = Waits {
        quiet: Duration::from_secs(60),
        ..Waits::default()
    };
    let terminal = start(FakeScreen::default(), waits);
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = {
        let (terminal, stop) = (Arc::clone(&terminal), Arc::clone(&stop));
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                terminal.feed(b".");
                thread::sleep(Duration::from_millis(1));
            }
        })
    };

    let asked = Instant::now();
    let facts = fresh(&terminal);
    let took = asked.elapsed();
    stop.store(true, Ordering::SeqCst);
    feeder.join().unwrap();

    assert!(facts.is_ok());
    assert!(took >= Duration::from_millis(300), "{took:?}");
    assert!(took < WAIT, "{took:?}");
    terminal.end();
}

#[test]
fn pos_an_open_frame_is_waited_for() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let waits = Waits {
        quiet_max: Duration::from_secs(60),
        ..Waits::default()
    };
    let terminal = start(screen, waits);
    terminal.feed(b"<");
    until("the frame's start is parsed", || read(&record).fed == b"<");
    let (done, answer) = mpsc::channel();
    let asker = Arc::clone(&terminal);
    thread::spawn(move || done.send(facts_of(&asker)));

    // Far longer than the quiet time: the open frame alone holds the answer back.
    assert!(answer.recv_timeout(Duration::from_millis(200)).is_err());
    terminal.feed(b"?>");

    let facts = answer
        .recv_timeout(WAIT)
        .expect("an answer after the frame");
    assert_eq!(facts, Ok(ScreenFacts { needs_you: true }));
    terminal.end();
}

#[test]
fn neg_a_panic_makes_only_this_screen_unavailable() {
    let terminal = start(FakeScreen::default().panic_on(b"boom"), Waits::default());
    let other = Terminal::start(&id(0x22), Box::<FakeScreen>::default(), Waits::default()).unwrap();

    feed(&terminal, b"boom".to_vec());

    until("the screen is unavailable", || terminal.is_lost());
    assert_eq!(fresh(&terminal), Err(Unavailable));
    feed(&terminal, b"more".to_vec());
    assert_eq!(fresh(&other), Ok(ScreenFacts { needs_you: false }));
    terminal.end();
    other.end();
}

#[test]
fn neg_a_hang_makes_the_screen_unavailable_and_blocks_nobody() {
    let (release, gate) = mpsc::channel();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, short_hang());
    let sessions = Sessions::new();
    let other = Terminal::start(&id(0x22), Box::<FakeScreen>::default(), Waits::default()).unwrap();
    sessions.add_terminal(id(0x11), Arc::clone(&terminal), Arc::new(SystemClock));
    sessions.add_terminal(id(0x22), Arc::clone(&other), Arc::new(SystemClock));

    feed(&terminal, b"stop".to_vec());
    until("the model is in the call", || read(&record).fed == b"stop");

    assert_eq!(fresh(&terminal), Err(Unavailable));
    assert_eq!(last_of(&terminal), None);
    assert_eq!(sessions.rows(&Caller::User), Vec::new());
    let found = sessions.terminal(&id(0x22)).unwrap();
    assert!(fresh(&found).is_ok());

    release.send(()).unwrap();
    until("the late model is dropped", || read(&record).dropped);
    assert_eq!(fresh(&terminal), Err(Unavailable));
    // The terminal and its writer hold it still; the parser has gone.
    until("the parser ends", || {
        Arc::strong_count(&terminal.shared) == 2
    });
    terminal.end();
    other.end();
}

#[test]
fn neg_a_hanging_parser_does_not_stop_the_program() {
    let (_release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, short_hang());
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());

    for _ in 0..256 {
        feed(&terminal, vec![b'.'; 4096]);
    }
    let asked = Instant::now();
    terminal.end();

    assert!(asked.elapsed() < Duration::from_secs(1));
    assert_eq!(last_of(&terminal), None);
    assert_eq!(read(&record).fed, b"stop");
}

#[test]
fn pos_a_slow_parser_loses_no_byte() {
    let screen = FakeScreen::default().on_feed(|_| thread::sleep(Duration::from_millis(1)));
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    let bytes: Vec<u8> = (b'a'..=b'z').cycle().take(1 << 20).collect();

    for chunk in bytes.chunks(4096) {
        feed(&terminal, chunk.to_vec());
    }

    until("every byte is parsed", || {
        read(&record).fed.len() >= bytes.len()
    });
    assert!(
        read(&record).fed == bytes,
        "the bytes are whole and in order"
    );
    assert!(fresh(&terminal).is_ok());
    terminal.end();
}

#[test]
fn neg_a_parser_that_is_never_idle_still_answers() {
    let screen = FakeScreen::default().on_feed(|_| thread::sleep(Duration::from_millis(2)));
    let terminal = start(screen, Waits::default());
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = {
        let (terminal, stop) = (Arc::clone(&terminal), Arc::clone(&stop));
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                terminal.feed(&[b'.'; 4096]);
            }
        })
    };
    until("the queue is full", || {
        terminal.shared.screen().queue.len() > PARSE_QUEUE_MAX / 2
    });

    let facts = fresh(&terminal);
    stop.store(true, Ordering::SeqCst);
    terminal.end();
    feeder.join().unwrap();

    assert!(facts.is_ok());
}

#[test]
fn neg_everyone_who_looks_finds_a_hang() {
    type Look = fn(&Terminal);
    let looks: [(&str, Look); 4] = [
        ("feed", |terminal| terminal.feed(b".")),
        ("fresh", |terminal| {
            assert_eq!(terminal.fresh(), Err(Unavailable));
        }),
        ("last", |terminal| assert_eq!(terminal.last(), None)),
        ("person_typed", |terminal| {
            assert_eq!(terminal.person_typed(b"x"), Ok(()));
        }),
    ];
    for (name, look) in looks {
        let (_release, gate) = mpsc::channel::<()>();
        let screen = FakeScreen::default().block_on(b"stop", gate);
        let record = screen.record();
        let terminal = start(screen, short_hang());
        terminal.feed(b"stop");
        until("the model is in the call", || !read(&record).fed.is_empty());
        until("the hang limit has passed", || {
            matches!(terminal.shared.screen().model,
                Model::Out(since) if since.elapsed() >= Duration::from_millis(50))
        });

        let looker = Arc::clone(&terminal);
        in_time(move || look(&looker));

        assert!(
            matches!(terminal.shared.screen().model, Model::Gone),
            "{name}"
        );
        terminal.end();
    }
}

/// `Sessions::owned` is not in this branch, so the table is asked what it has here.
#[test]
fn neg_the_table_does_not_wait_for_a_hanging_model() {
    let (_release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    let sessions = Sessions::new();
    sessions.add_terminal(id(0x11), Arc::clone(&terminal), Arc::new(SystemClock));
    terminal.feed(b"?");
    let known = Some(ScreenFacts { needs_you: true });
    until("the facts are known", || last_of(&terminal) == known);
    terminal.feed(b"stop");
    until("the model is in the call", || {
        read(&record).fed.ends_with(b"stop")
    });

    let asked = Instant::now();
    let rows = sessions.rows(&Caller::User);
    let found = sessions.terminal(&id(0x11)).unwrap();
    let facts = last_of(&found);

    assert!(asked.elapsed() < Duration::from_millis(100));
    assert_eq!((rows, facts), (Vec::new(), known));
    terminal.end();
}

#[test]
fn neg_hostile_output_reaches_no_log() {
    // A terminal has no handle of the host's log, so what could reach one is its text: its own
    // `Debug`, its errors and what the screen gives out.
    let screen = FakeScreen::default().panic_on(b"CANARY");
    let terminal = start(screen, Waits::default());
    let record = Arc::new(Mutex::new(PortRecord::default()));
    terminal.person_typed(b"CANARY typed").unwrap();
    let waiting = format!("{terminal:?}");
    terminal.connect(
        Box::new(FakeInput::new(&record)),
        Box::new(FakeResize::new(&record)),
    );
    terminal.feed(b"CANARY on the screen");
    until("the screen is unavailable", || terminal.is_lost());

    let output = Output {
        attach: b"CANARY".to_vec(),
        app: b"CANARY".to_vec(),
    };
    let texts = [
        waiting,
        format!("{terminal:?}"),
        format!("{output:?}"),
        format!("{:?}", fresh(&terminal)),
        format!("{:?}", TermIoError::Full),
    ];
    for text in texts {
        assert!(!text.contains("CANARY"), "{text}");
        assert!(!text.contains("67, 65, 78"), "{text}");
    }
    terminal.end();
}
