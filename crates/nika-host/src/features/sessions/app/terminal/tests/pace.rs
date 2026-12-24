//! The pace of the sizes: what the program's port gets of claims that come fast.

use super::super::state::locked;
use super::*;
use crate::features::sessions::domain::terminal::View;

/// Long enough that claims made one after the other fall within it, also on a loaded machine.
const EVERY: Duration = Duration::from_millis(500);

fn size(cols: u16, rows: u16) -> TermSize {
    TermSize::new(cols, rows).unwrap()
}

/// A terminal that keeps the pace, with one viewer and `port` connected to it.
fn paced(record: &Arc<Mutex<PortRecord>>, port: FakeResize) -> (Arc<Terminal>, u64) {
    let waits = Waits {
        size_every: EVERY,
        ..Waits::default()
    };
    let screen = Box::<FakeScreen>::default();
    let terminal = Terminal::start(&id(0x11), screen, waits).unwrap();
    terminal.connect(Box::new(FakeInput::new(record)), Box::new(port));
    let viewer = terminal.join(View::Attach, TermSize::DEFAULT).unwrap();
    (terminal, viewer)
}

fn claim(terminal: &Arc<Terminal>, viewer: u64, size: TermSize) {
    let terminal = Arc::clone(terminal);
    in_time(move || terminal.claim_for(viewer, Some(size)));
}

/// Whether the thread that keeps the pace has nothing left to do.
fn idle(terminal: &Terminal) -> bool {
    !locked(&terminal.shared.program).pacing
}

/// Long enough for the thread that keeps the pace to be asleep over the claim it found.
fn let_it_sleep() {
    thread::sleep(EVERY / 10);
}

#[test]
fn pos_two_sizes_within_the_pace_reach_the_port_that_far_apart() {
    let record = record_of_ports();
    let times = Arc::<Mutex<Vec<Instant>>>::default();
    let log = Arc::clone(&times);
    let port = FakeResize::new(&record).on_resize(move || read(&log).push(Instant::now()));
    let (terminal, viewer) = paced(&record, port);
    let (first, second) = (size(80, 24), size(90, 30));
    let asked = Instant::now();

    claim(&terminal, viewer, first);
    claim(&terminal, viewer, second);
    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, first]);

    until("the second is applied", || read(&times).len() == 3);
    assert_eq!(read(&record).sizes[2], second);
    // The pace lies between two changes of the wanted size, and a port call comes a little after
    // its change. So the bound is taken from before the first change: the second call is at least
    // `size_every` after that, not after the first call.
    let apart = read(&times)[2].duration_since(asked);
    assert!(apart >= EVERY, "{apart:?}");
    terminal.end();
}

#[test]
fn pos_of_three_sizes_only_the_first_and_the_last_reach_the_port() {
    let record = record_of_ports();
    let (terminal, viewer) = paced(&record, FakeResize::new(&record));
    let (first, second, last) = (size(80, 24), size(90, 30), size(100, 40));

    claim(&terminal, viewer, first);
    claim(&terminal, viewer, second);
    let_it_sleep();
    claim(&terminal, viewer, last);
    until("nothing is left", || idle(&terminal));

    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, first, last]);
    terminal.end();
}

#[test]
fn neg_a_claim_back_to_the_applied_size_leaves_nothing_to_do() {
    let record = record_of_ports();
    let (terminal, viewer) = paced(&record, FakeResize::new(&record));
    let (applied, other) = (size(80, 24), size(90, 30));

    claim(&terminal, viewer, applied);
    claim(&terminal, viewer, other);
    claim(&terminal, viewer, applied);
    until("the thread has nothing to do", || idle(&terminal));

    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, applied]);
    terminal.end();
}

#[test]
fn neg_a_claimant_that_leaves_during_the_wait_takes_its_size_along() {
    let record = record_of_ports();
    let (terminal, viewer) = paced(&record, FakeResize::new(&record));
    let (applied, held) = (size(80, 24), size(90, 30));

    claim(&terminal, viewer, applied);
    claim(&terminal, viewer, held);
    let_it_sleep();
    terminal.leave(viewer);
    until("the thread has nothing to do", || idle(&terminal));

    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, applied]);
    assert_eq!(terminal.size(), applied);
    terminal.end();
}

#[test]
fn neg_a_terminal_that_ends_during_the_wait_gets_no_call_and_leaves_no_thread() {
    let record = record_of_ports();
    let (terminal, viewer) = paced(&record, FakeResize::new(&record));
    let (applied, held) = (size(80, 24), size(90, 30));
    claim(&terminal, viewer, applied);
    claim(&terminal, viewer, held);
    let_it_sleep();

    terminal.end();

    // The handle of the test is the only one left.
    until("no thread is left", || {
        Arc::strong_count(&terminal.shared) == 1
    });
    assert_eq!(read(&record).sizes, [TermSize::DEFAULT, applied]);
    assert_eq!(terminal.size(), applied);
}

#[test]
fn pos_a_claim_made_during_the_port_call_of_the_pace_is_still_applied() {
    let record = record_of_ports();
    let (release, gate) = mpsc::channel::<()>();
    let mut calls = 0;
    // The third call is the first that the thread of the pace makes: it stays in it.
    let port = FakeResize::new(&record).on_resize(move || {
        calls += 1;
        if calls == 3 {
            let _ = gate.recv();
        }
    });
    let (terminal, viewer) = paced(&record, port);
    let (first, second, third) = (size(80, 24), size(90, 30), size(100, 40));
    claim(&terminal, viewer, first);
    claim(&terminal, viewer, second);
    until("the pace is in the port", || read(&record).sizes.len() == 3);

    claim(&terminal, viewer, third);
    drop(release);
    until("nothing is left", || idle(&terminal));

    assert_eq!(
        read(&record).sizes,
        [TermSize::DEFAULT, first, second, third]
    );
    terminal.end();
}

/// A thread that cannot be started.
fn no_thread(_: String, _: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    Err(std::io::ErrorKind::OutOfMemory.into())
}

#[test]
fn neg_a_pace_whose_thread_cannot_start_loses_no_size() {
    let record = record_of_ports();
    let (terminal, viewer) = paced(&record, FakeResize::new(&record));
    locked(&terminal.shared.program).helper = no_thread;
    let (first, second, third) = (size(80, 24), size(90, 30), size(100, 40));

    for size in [first, second, third] {
        claim(&terminal, viewer, size);
    }

    assert_eq!(
        read(&record).sizes,
        [TermSize::DEFAULT, first, second, third]
    );
    assert!(idle(&terminal));
    terminal.end();
}
