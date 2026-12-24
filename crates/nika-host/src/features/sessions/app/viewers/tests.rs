//! What a viewer is given: the repaint, the output after it, and a queue with a bound. The size
//! claims are in `claims`, the ends in `ends`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use crate::features::sessions::app::terminal::Waits;
use crate::features::sessions::app::terminal::tests::{
    WAIT, feed, in_time, record_of_ports, start, until,
};
use crate::features::sessions::domain::terminal::TerminalSink;
use crate::features::sessions::domain::terminal::fake::{
    FakeInput, FakeResize, FakeScreen, ScreenRecord, read,
};

mod claims;
mod ends;
mod turns;

/// A hang limit no test reaches.
fn never_hangs() -> Waits {
    Waits {
        hang: Duration::from_secs(60),
        ..Waits::default()
    }
}

fn size(cols: u16, rows: u16) -> TermSize {
    TermSize::new(cols, rows).unwrap()
}

fn watch(terminal: &Arc<Terminal>, view: View, size: TermSize) -> Viewer {
    let terminal = Arc::clone(terminal);
    in_time(move || terminal.watch(view, size)).unwrap()
}

/// The next thing the viewer gets, waiting for it for [`WAIT`] at most.
fn next(viewer: &Viewer) -> Next {
    viewer.next(WAIT)
}

/// A viewer that has taken its first repaint, so that it holds output from now on.
fn watching(terminal: &Arc<Terminal>, view: View) -> Viewer {
    let viewer = watch(terminal, view, TermSize::DEFAULT);
    assert!(matches!(next(&viewer), Next::Repaint { .. }));
    viewer
}

/// Waits until `count` bytes have been parsed and their output has been given out.
fn parsed(terminal: &Arc<Terminal>, record: &Mutex<ScreenRecord>, count: usize) {
    until("the output is parsed", || read(record).fed.len() >= count);
    until("the output is given out", || terminal.is_parsed());
}

/// Bytes whose place in the stream shows: a to z, over and over.
fn letters(count: usize) -> Vec<u8> {
    (b'a'..=b'z').cycle().take(count).collect()
}

#[test]
fn pos_a_viewer_gets_a_repaint_then_the_output_in_order() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    let viewer = watch(&terminal, View::Attach, size(100, 30));

    assert_eq!(
        next(&viewer),
        Next::Repaint {
            size: size(100, 30),
            bytes: Vec::new()
        }
    );
    terminal.feed(b"a");
    parsed(&terminal, &record, 1);
    terminal.feed(b"b");
    parsed(&terminal, &record, 2);

    assert_eq!(next(&viewer), Next::Out(b"ab".to_vec()));
    assert_eq!(viewer.next(Duration::ZERO), Next::Idle);
    terminal.end();
}

#[test]
fn neg_a_viewer_that_falls_behind_gets_a_repaint_and_not_half_a_sequence() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    let viewer = watching(&terminal, View::Attach);
    let bytes = letters(300 * 1024);

    for chunk in bytes.chunks(4096) {
        feed(&terminal, chunk.to_vec());
        assert!(terminal.held().iter().all(|&held| held <= QUEUE_MAX));
    }
    parsed(&terminal, &record, bytes.len());

    assert_eq!(terminal.held(), [0]);
    let repaint = Next::Repaint {
        size: TermSize::DEFAULT,
        bytes: bytes.clone(),
    };
    assert!(next(&viewer) == repaint, "a repaint of everything");
    assert_eq!(viewer.next(Duration::ZERO), Next::Idle);
    terminal.feed(b"after");
    assert_eq!(next(&viewer), Next::Out(b"after".to_vec()));
    terminal.end();
}

#[test]
fn neg_a_slow_viewer_does_not_delay_another() {
    let screen = FakeScreen::default();
    let terminal = start(screen, Waits::default());
    let slow = watching(&terminal, View::Attach);
    let viewer = watching(&terminal, View::Attach);
    let bytes = letters(1 << 20);
    let (done, answer) = mpsc::channel();
    let wanted = bytes.len();
    thread::spawn(move || {
        let mut seen = Vec::new();
        while seen.len() < wanted {
            match viewer.next(WAIT) {
                Next::Out(out) => seen.extend(out),
                // The fake's repaint is everything it was fed.
                Next::Repaint { bytes, .. } => seen = bytes,
                other => panic!("{other:?}"),
            }
        }
        done.send(seen)
    });

    for chunk in bytes.chunks(4096) {
        feed(&terminal, chunk.to_vec());
    }

    let seen = answer.recv_timeout(WAIT).expect("the other reads it all");
    assert!(seen == bytes, "whole and in order");
    assert!(matches!(next(&slow), Next::Repaint { .. }));
    terminal.end();
}

#[test]
fn pos_queue_items_are_never_cut() {
    const PIECE: usize = 16 * 1024;
    static SUFFIX: [u8; 131] = {
        let mut suffix = [b'.'; 131];
        suffix[127] = 0x1b;
        suffix[128] = b'[';
        suffix[129] = b'0';
        suffix[130] = b'm';
        suffix
    };
    let screen = FakeScreen::default().app_suffix(&SUFFIX);
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    let viewer = watching(&terminal, View::App);

    feed(&terminal, letters(4 * PIECE));
    parsed(&terminal, &record, 4 * PIECE);

    assert_eq!(terminal.held(), [4 * (PIECE + SUFFIX.len())]);
    for _ in 0..4 {
        let Next::Out(out) = next(&viewer) else {
            panic!("output");
        };
        assert!(out.len() <= CHUNK_MAX);
        assert_eq!(out.len(), PIECE + SUFFIX.len());
        assert!(out.ends_with(&SUFFIX));
    }
    assert_eq!(viewer.next(Duration::ZERO), Next::Idle);
    terminal.end();
}

#[test]
fn pos_each_view_gets_its_own_output() {
    let screen = FakeScreen::default().app_suffix(b"!");
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    let attach = watching(&terminal, View::Attach);
    let app = watching(&terminal, View::App);

    terminal.feed(b"x");
    parsed(&terminal, &record, 1);

    assert_eq!(next(&attach), Next::Out(b"x".to_vec()));
    assert_eq!(next(&app), Next::Out(b"x!".to_vec()));
    terminal.end();
}

#[test]
fn pos_every_viewer_repaints_after_a_change_of_size() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    let attach = watching(&terminal, View::Attach);
    let app = watching(&terminal, View::App);
    terminal.feed(b"old");
    parsed(&terminal, &record, 3);

    in_time({
        let terminal = Arc::clone(&terminal);
        move || terminal.claim_app(size(80, 24))
    })
    .unwrap();

    for viewer in [&attach, &app] {
        let repaint = Next::Repaint {
            size: size(80, 24),
            bytes: b"old".to_vec(),
        };
        assert_eq!(next(viewer), repaint);
        assert_eq!(viewer.next(Duration::ZERO), Next::Idle);
    }
    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, size(80, 24)]);
    terminal.end();
}

#[test]
fn neg_no_old_output_is_given_after_a_claim_while_the_model_is_busy() {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, never_hangs());
    let viewer = watching(&terminal, View::App);
    terminal.feed(b"old");
    parsed(&terminal, &record, 3);
    terminal.feed(b"stop");
    until("the model is in the call", || {
        read(&record).fed.ends_with(b"stop")
    });

    viewer.resize(size(80, 24));

    assert_eq!(viewer.next(Duration::ZERO), Next::Idle);
    release.send(()).unwrap();
    let repaint = Next::Repaint {
        size: size(80, 24),
        bytes: b"oldstop".to_vec(),
    };
    assert_eq!(next(&viewer), repaint);
    terminal.end();
}

#[test]
fn neg_output_that_never_rests_does_not_keep_the_repaint_away() {
    let screen = FakeScreen::default().on_feed(|_| thread::sleep(Duration::from_millis(2)));
    let terminal = start(screen, never_hangs());
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = {
        let (terminal, stop) = (Arc::clone(&terminal), Arc::clone(&stop));
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                terminal.feed(&[b'.'; 4096]);
            }
        })
    };
    until("output waits for the parser", || !terminal.is_parsed());

    let viewer = watch(&terminal, View::Attach, TermSize::DEFAULT);
    let first = next(&viewer);
    let readers = terminal.readers();
    stop.store(true, Ordering::SeqCst);
    terminal.end();
    feeder.join().unwrap();

    assert!(matches!(first, Next::Repaint { .. }));
    assert_eq!(readers, 0);
}

#[test]
fn neg_a_wait_that_runs_out_gives_the_parser_its_turn_back() {
    let (release, gate) = mpsc::channel::<()>();
    let screen = FakeScreen::default().block_on(b"stop", gate);
    let record = screen.record();
    let terminal = start(screen, never_hangs());
    let viewer = watch(&terminal, View::Attach, TermSize::DEFAULT);
    terminal.feed(b"stop");
    until("the model is in the call", || !read(&record).fed.is_empty());

    assert_eq!(viewer.next(Duration::from_millis(10)), Next::Idle);
    assert_eq!(terminal.readers(), 0);

    release.send(()).unwrap();
    assert!(matches!(next(&viewer), Next::Repaint { .. }));
    terminal.end();
}

#[test]
fn neg_screen_bytes_reach_no_debug_text() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let terminal = start(screen, Waits::default());
    let viewer = watch(&terminal, View::Attach, TermSize::DEFAULT);
    terminal.feed(b"CANARY");
    parsed(&terminal, &record, 6);

    let first = next(&viewer);
    let painted = matches!(&first, Next::Repaint { bytes, .. } if bytes == b"CANARY");
    assert!(painted, "the repaint holds the text");
    let texts = [
        format!("{first:?}"),
        format!("{:?}", Next::Out(b"CANARY".to_vec())),
        format!("{viewer:?}"),
    ];

    for text in texts {
        assert!(!text.contains("CANARY"), "{text}");
        assert!(!text.contains("67, 65, 78"), "{text}");
    }
    terminal.end();
}
