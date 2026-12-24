//! The thread `nika-host-usage`: when a refresh starts, and that one that failed leaves the next
//! its turn. No test waits for real time: a scan is held on a channel, and every wait is bounded.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

use super::{Rig, S1, demo, key, rig_with};
use crate::features::read::app::usage::Refreshed;
use crate::shared::demo_project;

const BOUND: Duration = Duration::from_secs(5);

fn one_file() -> Rig {
    let rig = rig_with(&[]);
    rig.session(S1, demo_project::DIR);
    rig.file(key(S1), 0, &[1]);
    rig
}

/// Waits until the refresh of the thread is over.
fn idle(rig: &Rig) {
    let end = Instant::now() + BOUND;
    while rig.service.is_running() {
        assert!(Instant::now() < end, "the refresh did not end");
        std::thread::yield_now();
    }
}

/// Holds the next scan until the sender is used or dropped; the receiver says it is in.
fn held(rig: &Rig) -> (Receiver<()>, Sender<()>) {
    let (entered, inside) = channel();
    let (release, gate) = channel::<()>();
    let gate = Mutex::new(gate);
    rig.files.on_scan(Box::new(move || {
        let _ = entered.send(());
        let _ = gate.lock().unwrap().recv_timeout(BOUND);
    }));
    (inside, release)
}

#[test]
fn neg_a_refresh_starts_at_most_once_a_minute() {
    let rig = one_file();
    let (sender, receiver) = channel();
    rig.files.on_scan(Box::new(move || {
        let _ = sender.send(std::thread::current().name().map(str::to_owned));
    }));

    assert!(rig.service.refresh_soon());
    idle(&rig);
    let thread = receiver.recv_timeout(BOUND).unwrap();
    assert_eq!(thread.as_deref(), Some("nika-host-usage"));
    assert_eq!(rig.total(&demo(), &key(S1)), 1);
    rig.clock.advance(Duration::from_millis(59_999));
    assert!(!rig.service.refresh_soon());
    rig.clock.advance(Duration::from_millis(1));
    assert!(rig.service.refresh_soon());
    idle(&rig);
}

#[test]
fn neg_two_threads_start_one_refresh() {
    let rig = one_file();
    let (inside, release) = held(&rig);
    let barrier = Barrier::new(2);

    let started: Vec<bool> = std::thread::scope(|scope| {
        let ask = || {
            barrier.wait();
            rig.service.refresh_soon()
        };
        let both = [scope.spawn(ask), scope.spawn(ask)];
        both.map(|one| one.join().unwrap()).to_vec()
    });

    assert_eq!(started.iter().filter(|&&one| one).count(), 1, "{started:?}");
    inside.recv_timeout(BOUND).unwrap();
    release.send(()).unwrap();
    idle(&rig);
    assert_eq!(rig.files.scans().len(), 1);
}

#[test]
fn neg_no_second_refresh_runs_beside_one() {
    let rig = one_file();
    let (inside, release) = held(&rig);
    assert!(rig.service.refresh_soon());
    inside.recv_timeout(BOUND).unwrap();
    rig.clock.advance(Duration::from_secs(60));

    assert!(!rig.service.refresh_soon());
    let beside = rig.refresh();
    // The state is read while a transcript is: no lock is held over the read.
    assert_eq!(rig.service.state().as_of, None);

    assert_eq!(beside, Refreshed::default());
    release.send(()).unwrap();
    idle(&rig);
    assert_eq!(rig.files.scans().len(), 1);
}

#[test]
fn neg_a_refresh_that_panics_does_not_stop_the_next() {
    let rig = one_file();
    let failed = AtomicBool::new(false);
    rig.files.on_scan(Box::new(move || {
        assert!(failed.swap(true, Ordering::SeqCst), "the first scan breaks");
    }));

    assert!(rig.service.refresh_soon());
    idle(&rig);
    rig.clock.advance(Duration::from_secs(60));
    assert!(rig.service.refresh_soon());
    idle(&rig);

    assert_eq!(rig.total(&demo(), &key(S1)), 1);
}

#[test]
fn neg_a_thread_that_cannot_start_does_not_stop_the_next() {
    let rig = one_file();
    let refuse = Arc::new(AtomicBool::new(true));
    let refused = Arc::clone(&refuse);
    rig.service.start_with(Box::new(move |job| {
        if refused.load(Ordering::SeqCst) {
            return Err(io::Error::other("no thread"));
        }
        job();
        Ok(())
    }));

    assert!(!rig.service.refresh_soon());
    assert!(!rig.service.is_running());
    refuse.store(false, Ordering::SeqCst);
    assert!(rig.service.refresh_soon(), "no minute to wait");
    assert_eq!(rig.total(&demo(), &key(S1)), 1);
}
