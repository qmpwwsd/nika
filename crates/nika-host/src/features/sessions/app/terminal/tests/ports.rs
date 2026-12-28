//! The program's side of a terminal: typed input, its size, the end and the two threads.

use std::io;
use std::sync::atomic::AtomicUsize;
use std::sync::{Mutex, OnceLock, Weak};

use super::*;
use crate::features::sessions::app::writer::{GuardedWriter, Permit};
use crate::features::sessions::domain::terminal::fake::ScreenRecord;
use crate::shared::clock::SystemClock;

fn ports() -> Arc<Mutex<PortRecord>> {
    Arc::default()
}

fn connect(terminal: &Arc<Terminal>, input: FakeInput, resize: FakeResize) {
    let terminal = Arc::clone(terminal);
    in_time(move || terminal.connect(Box::new(input), Box::new(resize)));
}

fn connect_fakes(terminal: &Arc<Terminal>, record: &Arc<Mutex<PortRecord>>) {
    connect(terminal, FakeInput::new(record), FakeResize::new(record));
}

fn end(terminal: &Arc<Terminal>) {
    let terminal = Arc::clone(terminal);
    in_time(move || terminal.end());
}

/// Waits until the screen, both ports and both threads are gone, after the last handle was.
fn all_gone(screen: &Mutex<ScreenRecord>, ports: &Mutex<PortRecord>, shared: &Weak<Shared>) {
    until("the screen is dropped", || read(screen).dropped);
    until("the input is dropped", || read(ports).input_dropped);
    until("the resize port is dropped", || read(ports).resize_dropped);
    until("both threads end", || shared.strong_count() == 0);
}

#[test]
fn neg_typing_after_the_end_fails() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let record = ports();
    connect_fakes(&terminal, &record);

    end(&terminal);

    assert_eq!(terminal.person_typed(b"x"), Err(TermIoError::Closed));
    until("the input is dropped", || read(&record).input_dropped);
}

#[test]
fn pos_typed_bytes_reach_the_program_in_order_even_from_before_it_started() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let record = ports();
    terminal.person_typed(b"first ").unwrap();

    connect_fakes(&terminal, &record);
    terminal.person_typed(b"second").unwrap();

    until("both are written", || {
        read(&record).written == b"first second"
    });
    end(&terminal);
}

#[test]
fn neg_a_blocked_write_does_not_hold_up_the_reader() {
    let screen = FakeScreen::default();
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    let record = ports();
    let (release, gate) = mpsc::channel::<()>();
    let input = FakeInput::new(&record).on_write(move |_| {
        let _ = gate.recv();
    });
    connect(&terminal, input, FakeResize::new(&record));

    assert_eq!(terminal.person_typed(b"x"), Ok(()));
    until("the write is in progress", || read(&record).written == b"x");
    feed(&terminal, b"after".to_vec());

    until("the model has it", || read(&seen).fed == b"after");
    // The screen is read on; only a fresh reading waits for the write (D-54).
    until("the screen is read", || terminal.last().is_some());
    let asked = Instant::now();
    terminal.end();
    assert!(asked.elapsed() < Duration::from_millis(100));
    drop(release);
    until("the input is dropped", || read(&record).input_dropped);
}

#[test]
fn neg_input_that_nobody_reads_is_refused() {
    let terminal = start(FakeScreen::default(), short_hang());
    let record = ports();
    let (release, gate) = mpsc::channel::<()>();
    let input = FakeInput::new(&record).on_write(move |_| {
        let _ = gate.recv();
    });
    connect(&terminal, input, FakeResize::new(&record));

    let asker = Arc::clone(&terminal);
    let refused = in_time(move || {
        let block = vec![b'x'; 65_536];
        let permit = Permit::for_test();
        (0..16).find_map(|_| asker.type_raw(&permit, &block).err())
    });

    assert_eq!(refused, Some(TermIoError::Full));
    assert!(terminal.shared.typed().queue.len() <= INPUT_QUEUE_MAX);
    let waiter = Arc::clone(&terminal);
    let room = in_time(move || waiter.wait_room(65_536, Duration::from_millis(50)));
    assert_eq!(room, Err(TermIoError::Full));
    assert_eq!(terminal.wait_room(0, Duration::ZERO), Ok(()));
    // Longer than the whole queue never fits, and is not waited for.
    let began = Instant::now();
    let never = terminal.wait_room(INPUT_QUEUE_MAX + 1, WAIT);
    assert_eq!(never, Err(TermIoError::Full));
    assert!(began.elapsed() < WAIT);
    end(&terminal);
    assert_eq!(terminal.wait_room(1, WAIT), Err(TermIoError::Closed));
    drop(release);
}

#[test]
fn neg_a_full_write_drops_all_that_waits_and_not_one_chunk() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let record = ports();
    let (release, gate) = mpsc::channel::<()>();
    let input = FakeInput::new(&record)
        .refusing(TermIoError::Full)
        .on_write(move |_| {
            let _ = gate.recv();
        });
    connect(&terminal, input, FakeResize::new(&record));
    assert_eq!(terminal.person_typed(&vec![b'a'; 40_000]), Ok(()));
    until("the first chunk is being written", || {
        !read(&record).written.is_empty()
    });
    let first = read(&record).written.len();

    drop(release);
    until("nothing waits", || terminal.shared.typed().queue.is_empty());
    assert_eq!(terminal.person_typed(b"next"), Ok(()));
    until("what came after is written", || {
        read(&record).written.ends_with(b"next")
    });

    assert_eq!(read(&record).written.len(), first + 4);
    end(&terminal);
}

#[test]
fn pos_both_threads_end_with_the_terminal() {
    let screen = FakeScreen::default();
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    let record = ports();
    connect_fakes(&terminal, &record);
    terminal.feed(b"last words?");
    let shared = Arc::downgrade(&terminal.shared);

    end(&terminal);

    until("the input is dropped", || read(&record).input_dropped);
    until("both threads end", || shared.strong_count() == 1);
    assert_eq!(read(&seen).fed, b"last words?");
    assert_eq!(last_of(&terminal), Some(ScreenFacts { needs_you: true }));
    drop(terminal);
    all_gone(&seen, &record, &shared);
}

#[test]
fn pos_a_terminal_dropped_without_an_end_ends_its_threads() {
    let screen = FakeScreen::default();
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    let record = ports();
    connect_fakes(&terminal, &record);
    let shared = Arc::downgrade(&terminal.shared);

    drop(terminal);

    all_gone(&seen, &record, &shared);
}

#[test]
fn neg_an_end_before_the_program_started_drops_what_comes_later() {
    let screen = FakeScreen::default();
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    let record = ports();
    end(&terminal);
    end(&terminal);

    connect_fakes(&terminal, &record);
    feed(&terminal, b"late".to_vec());

    assert!(read(&record).input_dropped);
    assert!(read(&record).resize_dropped);
    assert_eq!(read(&record).sizes, []);
    assert_eq!(read(&seen).fed, b"");
    let shared = Arc::downgrade(&terminal.shared);
    drop(terminal);
    all_gone(&seen, &record, &shared);
}

#[test]
fn neg_an_end_from_the_parser_thread_neither_hangs_nor_panics() {
    let itself: Arc<OnceLock<Weak<Terminal>>> = Arc::default();
    let inside = Arc::clone(&itself);
    let screen = FakeScreen::default().on_feed(move |_| {
        if let Some(terminal) = inside.get().and_then(Weak::upgrade) {
            terminal.end();
        }
    });
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    itself.set(Arc::downgrade(&terminal)).unwrap();
    let record = ports();
    connect_fakes(&terminal, &record);
    let shared = Arc::downgrade(&terminal.shared);

    terminal.feed(b"x");

    until("both threads end", || shared.strong_count() == 1);
    assert!(terminal.last().is_some());
    drop(terminal);
    all_gone(&seen, &record, &shared);
}

#[test]
fn neg_an_end_from_the_writer_thread_neither_hangs_nor_panics() {
    let screen = FakeScreen::default();
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    let record = ports();
    let itself = Arc::downgrade(&terminal);
    let input = FakeInput::new(&record).on_write(move |_| {
        if let Some(terminal) = itself.upgrade() {
            terminal.end();
        }
    });
    connect(&terminal, input, FakeResize::new(&record));
    let shared = Arc::downgrade(&terminal.shared);

    terminal.person_typed(b"x").unwrap();

    until("both threads end", || shared.strong_count() == 1);
    assert_eq!(terminal.person_typed(b"x"), Err(TermIoError::Closed));
    drop(terminal);
    all_gone(&seen, &record, &shared);
}

#[test]
fn neg_a_second_thread_that_cannot_start_ends_the_first() {
    let screen = FakeScreen::default();
    let seen = screen.record();
    let count = AtomicUsize::new(0);
    let starter = |name: String, body: Box<dyn FnOnce() + Send>| {
        if count.fetch_add(1, Ordering::SeqCst) == 0 {
            std_thread(name, body)
        } else {
            Err(io::Error::from(io::ErrorKind::OutOfMemory))
        }
    };

    let outcome = Terminal::start_with(&id(0x11), Box::new(screen), Waits::default(), &starter);

    assert!(outcome.is_err());
    until("the first thread ends", || read(&seen).dropped);
}

#[test]
fn pos_the_program_gets_the_current_size_when_it_connects() {
    let screen = FakeScreen::default();
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    let claimed = TermSize::new(80, 24).unwrap();
    terminal.set_size(claimed);
    let record = ports();

    connect_fakes(&terminal, &record);

    assert_eq!(read(&record).sizes, [claimed]);
    until("the model has it", || {
        read(&seen).sizes.last() == Some(&claimed)
    });
    terminal.set_size(claimed);
    assert_eq!(read(&record).sizes, [claimed]);
    end(&terminal);
}

#[test]
fn pos_a_resize_during_a_resize_ends_at_the_newest_size() {
    let screen = FakeScreen::default();
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    let record = ports();
    let (release, gate) = mpsc::channel::<()>();
    let resize = FakeResize::new(&record).on_resize(move || {
        let _ = gate.recv();
    });
    let connector = {
        let terminal = Arc::clone(&terminal);
        let input = FakeInput::new(&record);
        thread::spawn(move || terminal.connect(Box::new(input), Box::new(resize)))
    };
    until("the first resize is in progress", || {
        read(&record).sizes == [TermSize::DEFAULT]
    });
    let newest = TermSize::new(100, 30).unwrap();

    // Neither waits for the resize that stays in the call.
    for size in [TermSize::new(90, 20).unwrap(), newest] {
        let terminal = Arc::clone(&terminal);
        in_time(move || terminal.set_size(size));
    }
    until("the model has the newest size", || {
        read(&seen).sizes.last() == Some(&newest)
    });
    drop(release);
    connector.join().unwrap();

    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, newest]);
    end(&terminal);
}

#[test]
fn pos_the_table_gives_a_terminal_until_it_is_dropped() {
    let sessions = Sessions::new();
    let screen = FakeScreen::default();
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    let shared = Arc::downgrade(&terminal.shared);
    sessions.add_terminal(id(0x11), terminal, Arc::new(SystemClock));

    assert!(sessions.terminal(&id(0x11)).is_some());
    assert!(sessions.terminal(&id(0x22)).is_none());
    sessions.drop_terminal(&id(0x11));

    assert!(sessions.terminal(&id(0x11)).is_none());
    until("the screen is dropped", || read(&seen).dropped);
    until("both threads end", || shared.strong_count() == 0);
}

/// Nothing is connected, so the queue stays and each Escape leaves a mark in it.
#[test]
fn pos_what_leaves_the_queue_brings_the_later_marks_forward() {
    let terminal = start(FakeScreen::default(), Waits::default());
    // The writer gives the gate its clock; without one no Escape is marked.
    let _writer = GuardedWriter::new(Arc::clone(&terminal), Arc::new(SystemClock));
    terminal.person_typed(b"ab\x1b").unwrap();
    terminal.person_typed(b"cd\x1b").unwrap();
    let marks = || {
        let typed = terminal.shared.typed();
        typed.marks.iter().map(|mark| mark.0).collect::<Vec<_>>()
    };
    assert_eq!(marks(), [3, 6]);

    terminal.shared.typed().left(4);
    assert_eq!(marks(), [2]);
    terminal.shared.typed().left(2);

    assert!(marks().is_empty(), "{:?}", marks());
    end(&terminal);
}
