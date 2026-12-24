//! Who is refused, what a viewer gets when the program or the screen ends, and dropping one.

use super::*;

/// A hang limit that a healthy model does not reach on a loaded machine.
fn soon_hangs() -> Waits {
    Waits {
        hang: Duration::from_secs(1),
        ..Waits::default()
    }
}

/// Both viewers' next thing, and it stays so.
fn ends_with(viewer: &Viewer, reason: EndReason) {
    assert_eq!(next(viewer), Next::End(reason));
    assert_eq!(next(viewer), Next::End(reason));
}

fn refused(terminal: &Arc<Terminal>) -> Option<WatchError> {
    let terminal = Arc::clone(terminal);
    in_time(move || terminal.watch(View::App, TermSize::DEFAULT).err())
}

#[test]
fn neg_the_ninth_viewer_is_refused() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let mut viewers: Vec<Viewer> = (0..VIEWERS_MAX)
        .map(|_| watch(&terminal, View::Attach, TermSize::DEFAULT))
        .collect();

    assert_eq!(refused(&terminal), Some(WatchError::Full));
    viewers.pop();

    assert_eq!(refused(&terminal), None);
    terminal.end();
}

#[test]
fn pos_viewers_end_when_the_program_ends() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    let reads = watching(&terminal, View::Attach);
    // Has taken nothing: it gets the last picture first.
    let fresh = watch(&terminal, View::App, TermSize::DEFAULT);
    terminal.feed(b"abc");
    parsed(&terminal, &record, 3);

    terminal.end();

    assert_eq!(next(&reads), Next::Out(b"abc".to_vec()));
    ends_with(&reads, EndReason::Exited);
    let last = Next::Repaint {
        size: TermSize::DEFAULT,
        bytes: b"abc".to_vec(),
    };
    assert_eq!(next(&fresh), last);
    ends_with(&fresh, EndReason::Exited);
    assert_eq!(refused(&terminal), Some(WatchError::Ended));
    let claim = terminal.claim_app(TermSize::DEFAULT);
    assert_eq!(claim, Err(ClaimError::Ended));
}

#[test]
fn neg_an_end_stays_when_another_viewer_leaves_with_its_size() {
    let terminal = start(FakeScreen::default(), Waits::default());
    let stays = watching(&terminal, View::Attach);
    let leaves = watch(&terminal, View::Attach, size(80, 24));
    assert!(matches!(next(&stays), Next::Repaint { .. }));
    terminal.end();
    ends_with(&stays, EndReason::Exited);

    drop(leaves);

    ends_with(&stays, EndReason::Exited);
}

#[test]
fn neg_an_exit_stays_when_the_screen_breaks_after_it() {
    let screen = FakeScreen::default().on_repaint({
        let mut calls = 0;
        move || {
            calls += 1;
            assert!(calls == 1, "the second repaint broke");
        }
    });
    let terminal = start(screen, Waits::default());
    let told = watching(&terminal, View::Attach);
    let late = watch(&terminal, View::Attach, TermSize::DEFAULT);
    terminal.end();
    ends_with(&told, EndReason::Exited);

    ends_with(&late, EndReason::Unavailable);

    ends_with(&told, EndReason::Exited);
}

#[test]
fn neg_a_long_wait_finds_a_model_that_hangs() {
    let (_release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, soon_hangs());
    let viewer = watching(&terminal, View::Attach);
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());

    // Nobody else looks: the wait itself must, long before the minute is over.
    let next = in_time(move || viewer.next(Duration::from_secs(60)));

    assert_eq!(next, Next::End(EndReason::Unavailable));
    terminal.end();
}

#[test]
fn neg_output_still_being_parsed_at_the_end_is_not_lost() {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, never_hangs());
    let viewer = watching(&terminal, View::Attach);
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());

    terminal.end();
    assert_eq!(viewer.next(Duration::from_millis(10)), Next::Idle);
    release.send(()).unwrap();

    assert_eq!(next(&viewer), Next::Out(b"stop".to_vec()));
    ends_with(&viewer, EndReason::Exited);
}

#[test]
fn neg_viewers_of_a_broken_screen_end() {
    let (_release, gate) = mpsc::channel::<()>();
    let hangs = FakeScreen::default().block_on(b"stop", gate);
    let panics = FakeScreen::default().panic_on(b"stop");
    for (screen, waits) in [(hangs, soon_hangs()), (panics, Waits::default())] {
        let terminal = start(screen, waits);
        let attach = watching(&terminal, View::Attach);
        let app = watching(&terminal, View::App);

        feed(&terminal, b"stop".to_vec());
        // With the hanging model: the queue fills and the reader gets no room.
        for _ in 0..128 {
            feed(&terminal, vec![b'.'; 4096]);
        }

        ends_with(&attach, EndReason::Unavailable);
        ends_with(&app, EndReason::Unavailable);
        assert_eq!(refused(&terminal), Some(WatchError::Unavailable));
        let claim = terminal.claim_app(TermSize::DEFAULT);
        assert_eq!(claim, Err(ClaimError::Unavailable));
        terminal.end();
    }
}

#[test]
fn neg_a_repaint_that_hangs_keeps_its_own_caller_only() {
    let (release, gate) = mpsc::channel::<()>();
    let (entered, painting) = mpsc::channel::<()>();
    let screen = FakeScreen::default().on_repaint({
        let mut calls = 0;
        move || {
            calls += 1;
            if calls > 1 {
                let _ = entered.send(());
                let _ = gate.recv();
            }
        }
    });
    let terminal = start(screen, soon_hangs());
    let other = watching(&terminal, View::App);
    let hangs = watch(&terminal, View::Attach, TermSize::DEFAULT);
    let (done, answer) = mpsc::channel();
    thread::spawn(move || done.send(hangs.next(WAIT)));
    painting.recv_timeout(WAIT).expect("the repaint has begun");

    ends_with(&other, EndReason::Unavailable);
    drop(release);

    let late = answer.recv_timeout(WAIT).expect("an answer");
    assert_eq!(late, Next::End(EndReason::Unavailable));
    terminal.end();
}

#[test]
fn neg_a_repaint_that_panics_ends_every_viewer() {
    let screen = FakeScreen::default().on_repaint(|| panic!("the repaint broke"));
    let terminal = start(screen, Waits::default());
    let viewer = watch(&terminal, View::Attach, TermSize::DEFAULT);

    ends_with(&viewer, EndReason::Unavailable);
    terminal.end();
}

#[test]
fn neg_a_drop_does_not_wait_for_a_hanging_model() {
    let (_release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, never_hangs());
    let viewer = watching(&terminal, View::App);
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());

    in_time(move || drop(viewer));

    assert_eq!(terminal.held(), Vec::<usize>::new());
    terminal.end();
}

#[test]
fn neg_a_viewer_can_be_dropped_on_the_parser_thread_and_after_the_end() {
    let slot = Arc::new(Mutex::new(None::<Viewer>));
    let screen = FakeScreen::default().on_feed({
        let slot = Arc::clone(&slot);
        move |_| drop(read(&slot).take())
    });
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    *read(&slot) = Some(watching(&terminal, View::App));
    let late = watching(&terminal, View::Attach);

    terminal.feed(b"x");
    parsed(&terminal, &record, 1);
    assert_eq!(terminal.held(), [1]);
    terminal.end();

    in_time(move || drop(late));
    assert_eq!(terminal.held(), Vec::<usize>::new());
}
