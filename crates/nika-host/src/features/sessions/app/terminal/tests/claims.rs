//! Who may connect, what a refused size leaves behind, and what a resize does to the facts.

use super::*;

fn record_of_ports() -> Arc<Mutex<PortRecord>> {
    Arc::default()
}

fn connect(terminal: &Arc<Terminal>, record: &Arc<Mutex<PortRecord>>, resize: FakeResize) {
    let terminal = Arc::clone(terminal);
    let input = FakeInput::new(record);
    in_time(move || terminal.connect(Box::new(input), Box::new(resize)));
}

fn set_size(terminal: &Arc<Terminal>, size: TermSize) {
    let terminal = Arc::clone(terminal);
    in_time(move || terminal.set_size(size));
}

fn size(cols: u16, rows: u16) -> TermSize {
    TermSize::new(cols, rows).unwrap()
}

#[test]
fn neg_a_second_connect_changes_nothing_and_drops_what_it_brought() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let (first, second) = (record_of_ports(), record_of_ports());
    connect(&terminal, &first, FakeResize::new(&first));

    connect(&terminal, &second, FakeResize::new(&second));

    // Dropped before `connect` returned.
    assert!(read(&second).input_dropped);
    assert!(read(&second).resize_dropped);
    terminal.type_raw(b"x").unwrap();
    set_size(&terminal, size(80, 24));
    until("the first input has it", || read(&first).written == b"x");
    assert_eq!(read(&first).sizes, [TermSize::DEFAULT, size(80, 24)]);
    assert!(!read(&first).input_dropped);
    assert!(!read(&first).resize_dropped);
    assert_eq!(read(&second).written, b"");
    assert_eq!(read(&second).sizes, []);
    terminal.end();
}

#[test]
fn neg_a_refused_size_is_tried_again_by_the_same_claim() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let record = record_of_ports();
    let resize = FakeResize::new(&record).refusing_once(TermIoError::Full);

    connect(&terminal, &record, resize);
    // One call: the refusal starts no loop.
    assert_eq!(read(&record).sizes, [TermSize::DEFAULT]);
    set_size(&terminal, TermSize::DEFAULT);
    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, TermSize::DEFAULT]);
    set_size(&terminal, TermSize::DEFAULT);

    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, TermSize::DEFAULT]);
    terminal.end();
}

#[test]
fn neg_a_closed_port_is_not_given_the_same_size_again() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let record = record_of_ports();
    let resize = FakeResize::new(&record).refusing_once(TermIoError::Closed);
    connect(&terminal, &record, resize);

    set_size(&terminal, TermSize::DEFAULT);

    assert_eq!(read(&record).sizes, [TermSize::DEFAULT]);
    terminal.end();
}

#[test]
fn pos_a_claim_made_during_a_refused_resize_is_still_applied() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let record = record_of_ports();
    let (release, gate) = mpsc::channel::<()>();
    let resize = FakeResize::new(&record)
        .refusing_once(TermIoError::Full)
        .on_resize(move || {
            let _ = gate.recv();
        });
    let connector = {
        let (terminal, input) = (Arc::clone(&terminal), FakeInput::new(&record));
        thread::spawn(move || terminal.connect(Box::new(input), Box::new(resize)))
    };
    until("the first resize is in progress", || {
        !read(&record).sizes.is_empty()
    });

    set_size(&terminal, size(100, 30));
    drop(release);
    connector.join().unwrap();

    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, size(100, 30)]);
    terminal.end();
}

#[test]
fn neg_a_reading_that_waited_does_not_answer_from_the_old_size() {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let waits = Waits {
        hang: Duration::from_secs(60),
        ..Waits::default()
    };
    let terminal = start(screen, waits);
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());
    set_size(&terminal, size(80, 24));
    let (done, answer) = mpsc::channel();
    let asker = Arc::clone(&terminal);
    let seen = Arc::clone(&record);
    thread::spawn(move || {
        let facts = asker.fresh_facts();
        done.send((facts, read(&seen).read_at.last().copied()))
    });
    until("the reading waits for the model", || {
        terminal.shared.screen().readers == 1
    });

    release.send(()).unwrap();

    let (facts, read_at) = answer.recv_timeout(WAIT).expect("an answer");
    assert!(facts.is_ok());
    assert_eq!(read_at, Some(Some(size(80, 24))));
    terminal.end();
}

#[test]
fn neg_a_reading_right_after_a_resize_is_of_the_new_size() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let waits = Waits {
        quiet: Duration::ZERO,
        ..Waits::default()
    };
    let terminal = start(screen, waits);
    let asker = Arc::clone(&terminal);

    // Asked on the resizing thread, so most readings come before the parser has woken.
    let old = in_time(move || {
        (0..200_u16).find(|turn| {
            let claimed = size(80 + turn % 2, 24);
            asker.set_size(claimed);
            asker.fresh_facts().unwrap();
            read(&record).read_at.last() != Some(&Some(claimed))
        })
    });

    assert_eq!(old, None, "the turn whose reading had the old size");
    terminal.end();
}

#[test]
fn pos_a_resize_makes_the_facts_stale() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    assert!(fresh(&terminal).is_ok());

    set_size(&terminal, size(80, 24));

    until("the facts are read at the new size", || {
        read(&record).read_at.last() == Some(&Some(size(80, 24)))
    });
    terminal.end();
}

#[test]
fn neg_a_resize_after_the_end_holds_no_reading_back() {
    let screen = FakeScreen::default();
    let seen = screen.record();
    let terminal = start(screen, Waits::default());
    let shared = Arc::downgrade(&terminal.shared);
    terminal.end();
    until("both threads end", || shared.strong_count() == 1);

    set_size(&terminal, size(80, 24));

    assert!(fresh(&terminal).is_ok());
    assert_eq!(read(&seen).read_at.last(), Some(&Some(size(80, 24))));
    assert!(!read(&seen).dropped);
}
