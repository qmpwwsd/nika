//! The fresh reading: after the last written byte, within the longest wait, of the claimed size.

use std::cell::RefCell;
use std::sync::{OnceLock, Weak};

use super::super::state::locked;
use super::*;
use crate::features::sessions::domain::reading::{Ask, Reading};
use crate::features::sessions::domain::terminal::View;

/// How long an answer is watched for that must not come.
const NOT_YET: Duration = Duration::from_millis(200);

fn size(cols: u16, rows: u16) -> TermSize {
    TermSize::new(cols, rows).unwrap()
}

/// Waits that only the test ends: no hang and no longest wait is reached.
fn patient(quiet: Duration) -> Waits {
    Waits {
        quiet,
        quiet_max: Duration::from_secs(60),
        hang: Duration::from_secs(60),
        ..Waits::default()
    }
}

/// Asks on a thread of its own; the answer comes through the channel.
fn ask(terminal: &Arc<Terminal>) -> mpsc::Receiver<Result<Reading, Unavailable>> {
    let (done, answer) = mpsc::channel();
    let asker = Arc::clone(terminal);
    thread::spawn(move || done.send(asker.fresh()));
    answer
}

/// A terminal whose program reads its input only once the sender is dropped.
fn unread_input(waits: Waits) -> (Arc<Terminal>, mpsc::Sender<()>) {
    let record = record_of_ports();
    let (release, gate) = mpsc::channel::<()>();
    let input = FakeInput::new(&record).on_write(move |_| {
        let _ = gate.recv();
    });
    let terminal = start(FakeScreen::default(), waits);
    terminal.connect(Box::new(input), Box::new(FakeResize::new(&record)));
    (terminal, release)
}

#[test]
fn pos_a_reading_after_typed_bytes_waits_until_they_are_written() {
    let (terminal, release) = unread_input(patient(Duration::ZERO));
    terminal.person_typed(b"abc").unwrap();

    let answer = ask(&terminal);

    assert!(answer.recv_timeout(NOT_YET).is_err());
    drop(release);
    assert!(answer.recv_timeout(WAIT).expect("an answer").is_ok());
    terminal.end();
}

#[test]
fn pos_a_reading_counts_its_quiet_from_the_write() {
    let quiet = Duration::from_millis(200);
    let (terminal, release) = unread_input(patient(quiet));
    terminal.person_typed(b"abc").unwrap();
    let answer = ask(&terminal);
    // The output has rested for longer than the quiet time before the write returns.
    thread::sleep(Duration::from_millis(250));

    let released = Instant::now();
    drop(release);

    assert!(answer.recv_timeout(WAIT).expect("an answer").is_ok());
    assert!(released.elapsed() >= quiet, "{:?}", released.elapsed());
    terminal.end();
}

/// The write ends later than the longest wait: that wait counts from the write, not from the
/// call, so the quiet time after the written bytes is still waited for.
#[test]
fn pos_a_write_longer_than_the_longest_wait_still_gets_its_quiet_time() {
    let waits = Waits {
        quiet: Duration::from_millis(200),
        quiet_max: Duration::from_millis(300),
        hang: Duration::from_secs(60),
        ..Waits::default()
    };
    let (terminal, release) = unread_input(waits);
    terminal.person_typed(b"abc").unwrap();
    let answer = ask(&terminal);
    thread::sleep(Duration::from_millis(500));

    let released = Instant::now();
    drop(release);

    assert!(answer.recv_timeout(WAIT).expect("an answer").is_ok());
    assert!(
        released.elapsed() >= waits.quiet,
        "{:?}",
        released.elapsed()
    );
    terminal.end();
}

#[test]
fn neg_a_program_that_does_not_read_gives_unavailable_and_keeps_the_screen() {
    // Also the model's hang limit: long, so that a stalled machine does not lose the screen.
    let waits = Waits {
        hang: Duration::from_secs(1),
        ..Waits::default()
    };
    let (terminal, release) = unread_input(waits);
    terminal.person_typed(b"abc").unwrap();

    assert_eq!(ask(&terminal).recv_timeout(WAIT).unwrap(), Err(Unavailable));

    drop(release);
    assert!(ask(&terminal).recv_timeout(WAIT).unwrap().is_ok());
    terminal.end();
}

#[test]
fn neg_output_without_a_pause_is_read_after_the_longest_wait() {
    let waits = Waits {
        quiet: Duration::from_secs(60),
        quiet_max: Duration::from_millis(100),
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
    let answer = ask(&terminal).recv_timeout(WAIT);
    let took = asked.elapsed();
    stop.store(true, Ordering::SeqCst);
    feeder.join().unwrap();

    assert!(answer.expect("an answer").is_ok());
    assert!(took >= waits.quiet_max, "{took:?}");
    terminal.end();
}

#[test]
fn neg_claims_without_a_pause_do_not_keep_a_reading_past_the_longest_wait() {
    let handle = Arc::<OnceLock<Weak<Terminal>>>::default();
    let claimed = Arc::clone(&handle);
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    // Every resize brings a new claim: the model never has the wanted size for long.
    let screen = FakeScreen::default().on_resize(move |now| {
        thread::sleep(Duration::from_millis(1));
        let terminal = claimed.get().and_then(Weak::upgrade);
        if let Some(terminal) = terminal.filter(|_| !stopped.load(Ordering::SeqCst)) {
            terminal.set_size(size(161 - now.cols(), 24));
        }
    });
    let waits = Waits {
        quiet: Duration::from_secs(60),
        quiet_max: Duration::from_millis(100),
        ..Waits::default()
    };
    let terminal = start(screen, waits);
    handle.set(Arc::downgrade(&terminal)).unwrap();
    terminal.set_size(size(80, 24));

    let answer = ask(&terminal).recv_timeout(WAIT);
    stop.store(true, Ordering::SeqCst);

    assert!(answer.expect("an answer").is_ok());
    terminal.end();
}

#[test]
fn pos_a_late_reading_is_of_the_size_claimed_before_the_call() {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    // Late from the start.
    let waits = Waits {
        quiet_max: Duration::ZERO,
        hang: Duration::from_secs(60),
        ..Waits::default()
    };
    let terminal = start(screen, waits);
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());
    terminal.set_size(size(80, 24));
    let (done, answer) = mpsc::channel();
    let asker = Arc::clone(&terminal);
    thread::spawn(move || done.send(asker.fresh()));
    until("the reading waits for the model", || {
        terminal.shared.screen().readers == 1
    });
    // The first reading made from here on is the asked one: the parser gives way to it.
    let before = read(&record).read_at.len();

    release.send(()).unwrap();

    assert!(answer.recv_timeout(WAIT).expect("an answer").is_ok());
    let read_at = read(&record).read_at.get(before).copied();
    assert_eq!(read_at, Some(Some(size(80, 24))));
    terminal.end();
}

thread_local! {
    /// A claim that the thread of the pace, which cannot start, sees come in the meantime.
    static LATER: RefCell<Option<(Weak<Terminal>, u64, TermSize)>> = const { RefCell::new(None) };
}

fn no_thread_and_a_later_claim(_: String, _: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    if let Some((terminal, viewer, size)) = LATER.take()
        && let Some(terminal) = terminal.upgrade()
    {
        terminal.claim_for(viewer, Some(size));
    }
    Err(std::io::ErrorKind::OutOfMemory.into())
}

#[test]
fn pos_a_claim_that_came_later_wins_over_the_older_one() {
    let record = record_of_ports();
    let waits = Waits {
        size_every: Duration::from_secs(60),
        ..Waits::default()
    };
    let screen = Box::<FakeScreen>::default();
    let terminal = Terminal::start(&id(0x11), screen, waits).unwrap();
    terminal.connect(
        Box::new(FakeInput::new(&record)),
        Box::new(FakeResize::new(&record)),
    );
    let viewer = terminal.join(View::Attach, TermSize::DEFAULT).unwrap();
    // The first change is free; the pace holds the next one back.
    terminal.claim_for(viewer, Some(size(80, 24)));
    locked(&terminal.shared.program).helper = no_thread_and_a_later_claim;
    LATER.set(Some((Arc::downgrade(&terminal), viewer, size(100, 40))));

    terminal.claim_for(viewer, Some(size(90, 30)));

    assert_eq!(terminal.size(), size(100, 40));
    assert_eq!(read(&record).sizes.last(), Some(&size(100, 40)));
    terminal.end();
}

#[test]
fn neg_a_model_that_panics_gives_unavailable() {
    let terminal = start(FakeScreen::default().panic_on_reading(), Waits::default());

    assert_eq!(ask(&terminal).recv_timeout(WAIT).unwrap(), Err(Unavailable));

    assert_eq!(terminal.last(), None);
    terminal.end();
}

#[test]
fn neg_before_the_first_reading_there_is_no_last_one() {
    let waits = patient(Duration::from_secs(60));
    let terminal = start(FakeScreen::default(), waits);

    assert_eq!(terminal.last(), None);
    terminal.end();
}

#[test]
fn pos_last_gives_the_newest_reading_without_waiting() {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, patient(Duration::ZERO));
    let reading = ask(&terminal).recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(terminal.last().as_deref(), Some(&reading));
    terminal.feed(b"?");
    until("the question is read", || {
        terminal.last().is_some_and(|r| r.ask == Some(Ask::Confirm))
    });
    terminal.feed(b"stop");
    until("the model is in the call", || {
        read(&record).fed.ends_with(b"stop")
    });

    let asked = Instant::now();
    let last = terminal.last();

    assert!(asked.elapsed() < Duration::from_millis(100));
    assert_eq!(last.map(|r| r.ask), Some(Some(Ask::Confirm)));
    drop(release);
    terminal.end();
}
