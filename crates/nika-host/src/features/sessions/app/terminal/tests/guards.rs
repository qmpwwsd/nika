//! The guards around foreign code and the waits: what each of them keeps alive or lets go.

use super::*;
use crate::features::sessions::app::viewers::{EndReason, Next};
use crate::features::sessions::domain::terminal::View;

/// A hang limit no test reaches: only what the test does ends a wait.
fn never_hangs() -> Waits {
    Waits {
        hang: Duration::from_secs(60),
        ..Waits::default()
    }
}

#[test]
fn pos_a_model_that_comes_back_late_with_nobody_looking_is_kept() {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let waits = Waits {
        hang: Duration::from_millis(200),
        ..Waits::default()
    };
    let terminal = start(screen, waits);
    terminal.feed(b"stop?");
    until("the model is in the call", || !read(&record).fed.is_empty());
    // Read through the lock alone: nothing here looks at the hang limit.
    until("the hang limit has passed", || {
        matches!(terminal.shared.screen().model,
            Model::Out(since) if since.elapsed() >= waits.hang)
    });

    release.send(()).unwrap();
    until("the call has ended", || {
        !matches!(terminal.shared.screen().model, Model::Out(_))
    });

    assert!(matches!(terminal.shared.screen().model, Model::Home(_)));
    assert_eq!(fresh(&terminal), Ok(ScreenFacts { needs_you: true }));
    terminal.end();
}

#[test]
fn neg_a_reading_that_waited_for_the_model_gives_the_parser_its_turn_back() {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, never_hangs());
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());
    let (done, answer) = mpsc::channel();
    let asker = Arc::clone(&terminal);
    thread::spawn(move || done.send(asker.fresh()));
    until("the reading waits for the model", || {
        terminal.shared.screen().readers == 1
    });

    release.send(()).unwrap();
    assert!(answer.recv_timeout(WAIT).expect("an answer").is_ok());
    feed(&terminal, b"after".to_vec());

    until("the parser goes on", || read(&record).fed == b"stopafter");
    terminal.end();
}

#[test]
fn neg_a_queue_that_stays_full_loses_the_screen_and_frees_the_reader() {
    // No one call reaches the hang limit; a feed and a repaint in a row pass it, and between
    // them nothing is taken from the queue.
    let hang = Duration::from_secs(2);
    let call = hang * 7 / 10;
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default()
        // The first feed waits for the gate too; a dropped sender lets every later one by.
        .on_feed(move |_| {
            let _ = gate.recv();
            thread::sleep(call);
        })
        .on_repaint(move || thread::sleep(call));
    let record = screen.record();
    let terminal = start(
        screen,
        Waits {
            hang,
            ..Waits::default()
        },
    );
    let viewer = terminal.watch(View::Attach, TermSize::DEFAULT).unwrap();
    let (done, answer) = mpsc::channel();
    let feeder = Arc::clone(&terminal);
    thread::spawn(move || {
        feeder.feed(&vec![b'.'; 2 * PARSE_QUEUE_MAX]);
        done.send(())
    });
    until("the queue is full behind a feed", || {
        !read(&record).fed.is_empty() && terminal.shared.screen().queue.len() == PARSE_QUEUE_MAX
    });
    let (seen, next) = mpsc::channel();
    thread::spawn(move || seen.send(viewer.next(WAIT)));
    until("the viewer waits for the model", || terminal.readers() == 1);
    drop(release);

    answer.recv_timeout(WAIT).expect("the reader is freed");
    assert_eq!(terminal.last(), None);
    assert_eq!(
        next.recv_timeout(WAIT).expect("the viewer is answered"),
        Next::End(EndReason::Unavailable)
    );
    terminal.end();
}

#[test]
fn neg_a_write_that_panics_closes_the_input_and_not_the_screen() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let record = record_of_ports();
    let input = FakeInput::new(&record).on_write(|_| panic!("the write broke"));
    terminal.connect(Box::new(input), Box::new(FakeResize::new(&record)));

    assert_eq!(terminal.person_typed(b"x"), Ok(()));

    until("the input is closed", || {
        terminal.person_typed(b"y") == Err(TermIoError::Closed)
    });
    until("the input is dropped", || read(&record).input_dropped);
    assert!(fresh(&terminal).is_ok());
    terminal.end();
}

#[test]
fn neg_a_resize_that_panics_reaches_no_caller_and_keeps_the_port() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let record = record_of_ports();
    let mut calls = 0;
    let resize = FakeResize::new(&record).on_resize(move || {
        calls += 1;
        assert!(calls > 1, "the resize broke");
    });
    let connector = Arc::clone(&terminal);
    let input = FakeInput::new(&record);

    in_time(move || connector.connect(Box::new(input), Box::new(resize)));
    let claimed = TermSize::new(80, 24).unwrap();
    terminal.set_size(claimed);

    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, claimed]);
    assert!(!read(&record).resize_dropped);
    terminal.end();
}

#[test]
fn neg_an_end_frees_a_reader_that_waits_for_room() {
    let (_release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, never_hangs());
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());
    let (done, answer) = mpsc::channel();
    let feeder = Arc::clone(&terminal);
    thread::spawn(move || {
        feeder.feed(&vec![b'.'; PARSE_QUEUE_MAX + 4096]);
        done.send(())
    });
    until("the queue is full", || {
        terminal.shared.screen().queue.len() == PARSE_QUEUE_MAX
    });

    terminal.end();

    answer.recv_timeout(WAIT).expect("the reader is freed");
}

#[test]
fn neg_an_input_that_has_closed_refuses_what_is_typed() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let record = record_of_ports();
    let input = FakeInput::new(&record).refusing(TermIoError::Closed);
    terminal.connect(Box::new(input), Box::new(FakeResize::new(&record)));

    assert_eq!(terminal.person_typed(b"x"), Ok(()));

    until("typing is refused", || {
        terminal.person_typed(b"y") == Err(TermIoError::Closed)
    });
    until("the input is dropped", || read(&record).input_dropped);
    terminal.end();
}
