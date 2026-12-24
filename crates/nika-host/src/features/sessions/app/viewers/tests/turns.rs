//! Who is next with the model: the viewers and readings that wait for it, and the parser.

use std::sync::{OnceLock, Weak};

use super::*;
use crate::features::sessions::app::terminal::PARSE_QUEUE_MAX;

/// Where a hook of the model finds the terminal that runs it.
type Slot = Arc<OnceLock<Weak<Terminal>>>;

/// A terminal whose model claims the other of 81 and 82 columns inside every resize, with the
/// app view that lets it. The claims go on until the terminal has ended.
fn claimed_in_every_resize(screen: FakeScreen, waits: Waits) -> (Arc<Terminal>, Viewer) {
    let slot = Slot::default();
    let inside = Arc::clone(&slot);
    let screen = screen.on_resize(move |given| {
        let Some(terminal) = inside.get().and_then(Weak::upgrade) else {
            return;
        };
        let cols = if given == size(81, 24) { 82 } else { 81 };
        let _ = terminal.claim_app(size(cols, 24));
    });
    let terminal = start(screen, waits);
    let viewer = watch(&terminal, View::App, TermSize::DEFAULT);
    slot.set(Arc::downgrade(&terminal)).unwrap();
    assert_eq!(terminal.claim_app(size(81, 24)), Ok(()));
    (terminal, viewer)
}

#[test]
fn neg_bytes_of_a_claim_during_a_resize_are_not_fed_at_the_older_size() {
    let (release, gate) = mpsc::channel::<()>();
    let (entered, painting) = mpsc::channel::<()>();
    let slot = Slot::default();
    let inside = Arc::clone(&slot);
    let screen = FakeScreen::default()
        .on_repaint(move || {
            let _ = entered.send(());
            let _ = gate.recv();
        })
        // During the resize to 81 a claim of 82 comes, and what the program draws for it.
        .on_resize(move |given| {
            if given == size(81, 24)
                && let Some(terminal) = inside.get().and_then(Weak::upgrade)
            {
                assert_eq!(terminal.claim_app(size(82, 24)), Ok(()));
                terminal.feed(b"answer");
            }
        });
    let record = screen.record();
    let fed_at = Arc::new(Mutex::new(Vec::new()));
    let (sizes, log) = (Arc::clone(&record), Arc::clone(&fed_at));
    let screen = screen.on_feed(move |bytes| {
        let cols = read(&sizes).sizes.last().map(|size| size.cols());
        read(&log).push((cols, bytes.len()));
    });
    let terminal = start(screen, never_hangs());
    slot.set(Arc::downgrade(&terminal)).unwrap();
    let viewer = Arc::new(watch(&terminal, View::App, TermSize::DEFAULT));
    let first = asks(&viewer, WAIT);
    painting.recv_timeout(WAIT).expect("the repaint has begun");

    // The parser is owed a feed after the repaint, with the resize to 81 due.
    terminal.feed(b"old");
    assert_eq!(terminal.claim_app(size(81, 24)), Ok(()));
    drop(release);

    assert!(first.recv_timeout(WAIT).is_ok());
    parsed(&terminal, &record, 9);
    assert_eq!(*read(&fed_at), [(Some(81), 3), (Some(82), 6)]);
    terminal.end();
}

#[test]
fn neg_a_claim_in_every_resize_does_not_starve_the_parser() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let waits = Waits {
        hang: Duration::from_secs(1),
        ..Waits::default()
    };
    let (terminal, _viewer) = claimed_in_every_resize(screen, waits);
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = repeats(&stop, {
        let terminal = Arc::clone(&terminal);
        move || {
            terminal.feed(&[b'.'; 4096]);
            thread::sleep(Duration::from_millis(1));
        }
    });
    let asked = Instant::now();

    until("output is parsed for longer than the hang limit", || {
        terminal.last_facts().is_none()
            || (asked.elapsed() >= 2 * waits.hang && read(&record).fed.len() > PARSE_QUEUE_MAX)
    });
    stop.store(true, Ordering::SeqCst);

    assert!(terminal.last_facts().is_some(), "the screen is lost");
    terminal.end();
    feeder.join().unwrap();
}

#[test]
fn neg_a_claim_in_every_resize_does_not_keep_a_reading() {
    let (terminal, _viewer) = claimed_in_every_resize(FakeScreen::default(), never_hangs());
    let asker = Arc::clone(&terminal);

    assert!(in_time(move || asker.fresh_facts()).is_ok());
    terminal.end();
}

/// Calls `next` on a thread of its own.
fn asks(viewer: &Arc<Viewer>, wait: Duration) -> mpsc::Receiver<Next> {
    let (done, answer) = mpsc::channel();
    let viewer = Arc::clone(viewer);
    thread::spawn(move || done.send(viewer.next(wait)));
    answer
}

fn repainted(next: Next) -> Vec<u8> {
    match next {
        Next::Repaint { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

/// `count` viewers of a model that is held in the call that is fed `stop`, with `queued` behind
/// it. They join before, so that no resize is due at the hold.
fn held_in_a_call(
    count: usize,
    queued: &[u8],
) -> (Arc<Terminal>, Vec<Arc<Viewer>>, mpsc::Sender<()>) {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, never_hangs());
    let viewers = (0..count)
        .map(|_| Arc::new(watch(&terminal, View::Attach, TermSize::DEFAULT)))
        .collect();
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());
    terminal.feed(queued);
    (terminal, viewers, release)
}

#[test]
fn neg_the_parser_gets_a_feed_between_two_repaints() {
    let (terminal, viewers, release) = held_in_a_call(2, b"more");
    let answers = [asks(&viewers[0], WAIT), asks(&viewers[1], WAIT)];
    until("both wait for the model", || terminal.readers() == 2);

    release.send(()).unwrap();

    let mut seen = answers.map(|answer| repainted(answer.recv_timeout(WAIT).expect("an answer")));
    seen.sort();
    assert_eq!(seen, [b"stop".to_vec(), b"stopmore".to_vec()]);
    terminal.end();
}

#[test]
fn neg_the_parser_gets_a_feed_between_a_reading_and_a_repaint() {
    let (terminal, viewers, release) = held_in_a_call(1, b"?");
    let repaint = asks(&viewers[0], WAIT);
    let (done, facts) = mpsc::channel();
    let asker = Arc::clone(&terminal);
    thread::spawn(move || done.send(asker.fresh_facts()));
    until("both wait for the model", || terminal.readers() == 2);

    release.send(()).unwrap();

    let bytes = repainted(repaint.recv_timeout(WAIT).expect("a repaint"));
    let facts = facts.recv_timeout(WAIT).expect("facts").unwrap();
    // Whoever came second saw what the parser fed in between.
    assert!(bytes.ends_with(b"?") || facts.needs_you);
    terminal.end();
}

/// Takes what the viewer gets until the repaint of `last`; false when it ends first.
fn follows(viewer: Viewer, last: TermSize) -> mpsc::Receiver<bool> {
    let (done, answer) = mpsc::channel();
    thread::spawn(move || {
        loop {
            match viewer.next(WAIT) {
                Next::Repaint { size, .. } if size == last => return done.send(true),
                Next::End(_) => return done.send(false),
                _ => {}
            }
        }
    });
    answer
}

/// Calls `call` over and over on a thread of its own, until `stop`.
fn repeats(
    stop: &Arc<AtomicBool>,
    mut call: impl FnMut() + Send + 'static,
) -> thread::JoinHandle<()> {
    let stop = Arc::clone(stop);
    thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            call();
        }
    })
}

#[test]
fn neg_claims_without_a_pause_do_not_cost_the_screen() {
    let screen = FakeScreen::default()
        .on_repaint(|| thread::sleep(Duration::from_millis(3)))
        // A resize costs a real model time too.
        .on_resize(|_| thread::sleep(Duration::from_millis(1)));
    let record = screen.record();
    let waits = Waits {
        hang: Duration::from_secs(1),
        ..Waits::default()
    };
    let terminal = start(screen, waits);
    let last = size(111, 33);
    let answers: Vec<_> = (0..VIEWERS_MAX)
        .map(|_| follows(watch(&terminal, View::App, TermSize::DEFAULT), last))
        .collect();
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = repeats(&stop, {
        let terminal = Arc::clone(&terminal);
        move || {
            terminal.feed(&[b'.'; 4096]);
            // A pace, so that the repaints of everything fed stay small.
            thread::sleep(Duration::from_millis(1));
        }
    });
    let claimer = repeats(&stop, {
        let terminal = Arc::clone(&terminal);
        let mut turn = 0;
        move || {
            turn ^= 1;
            let _ = terminal.claim_app(size(80 + turn, 24));
        }
    });
    let asked = Instant::now();

    until("output is parsed for longer than the hang limit", || {
        terminal.last_facts().is_none()
            || (asked.elapsed() >= 2 * waits.hang && read(&record).fed.len() > PARSE_QUEUE_MAX)
    });
    stop.store(true, Ordering::SeqCst);
    claimer.join().unwrap();

    assert!(terminal.last_facts().is_some(), "the screen is lost");
    assert_eq!(terminal.claim_app(last), Ok(()));
    for answer in answers {
        assert_eq!(answer.recv_timeout(WAIT), Ok(true), "a repaint");
    }
    feeder.join().unwrap();
    terminal.end();
}

#[test]
fn pos_a_reading_returns_under_output_that_never_rests_between_repaints() {
    let screen = FakeScreen::default().on_feed(|_| thread::sleep(Duration::from_millis(2)));
    let terminal = start(screen, never_hangs());
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = repeats(&stop, {
        let terminal = Arc::clone(&terminal);
        move || terminal.feed(&[b'.'; 4096])
    });
    until("output waits for the parser", || !terminal.is_parsed());
    let viewer = watch(&terminal, View::Attach, TermSize::DEFAULT);

    for _ in 0..2 {
        assert!(matches!(next(&viewer), Next::Repaint { .. } | Next::Out(_)));
        let asker = Arc::clone(&terminal);
        assert!(in_time(move || asker.fresh_facts()).is_ok());
    }
    stop.store(true, Ordering::SeqCst);
    terminal.end();
    feeder.join().unwrap();
}

#[test]
fn neg_a_second_thread_in_next_gives_its_place_back() {
    let (terminal, viewers, release) = held_in_a_call(1, b"");
    // Longer than any wait of the test: only the place it gives back ends `until`.
    let long = Duration::from_secs(60);
    let answers = [asks(&viewers[0], long), asks(&viewers[0], long)];
    until("both wait for the model", || terminal.readers() == 2);

    release.send(()).unwrap();

    until("neither holds the parser back", || terminal.readers() == 0);
    terminal.feed(b"x");
    let mut seen = answers.map(|answer| format!("{:?}", answer.recv_timeout(WAIT)));
    seen.sort();
    assert!(seen[0].starts_with("Ok(Out(1))"), "{seen:?}");
    assert!(seen[1].starts_with("Ok(Repaint"), "{seen:?}");
    terminal.end();
}

#[test]
fn neg_a_claim_during_a_repaint_brings_a_second_repaint() {
    let (release, gate) = mpsc::channel::<()>();
    let (entered, painting) = mpsc::channel::<()>();
    let screen = FakeScreen::default().on_repaint(move || {
        let _ = entered.send(());
        let _ = gate.recv();
    });
    let terminal = start(screen, never_hangs());
    let viewer = Arc::new(watch(&terminal, View::Attach, TermSize::DEFAULT));
    let first = asks(&viewer, WAIT);
    painting.recv_timeout(WAIT).expect("the repaint has begun");
    let claimed = size(80, 24);

    viewer.resize(claimed);
    drop(release);

    let repaint = |size| Next::Repaint {
        size,
        bytes: Vec::new(),
    };
    assert_eq!(first.recv_timeout(WAIT), Ok(repaint(TermSize::DEFAULT)));
    assert_eq!(next(&viewer), repaint(claimed));
    terminal.end();
}
