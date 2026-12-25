//! One lock, one interrupt slot, the requests a second, and an agent that ends.

use super::*;

const BUSY: ConflictReason = ConflictReason::BusySwitching;

/// Takes the lock within `limit` and lets it go.
fn take(limit: Duration) -> impl FnOnce(&GuardedWriter) -> Result<(), Refused> + Send + 'static {
    move |writer| writer.hold(Wait::UpTo(limit)).map(drop)
}

#[test]
fn neg_a_second_hold_is_refused_at_once_and_a_waiting_one_after_its_limit() {
    let rig = Rig::idle();
    let _held = rig.held();
    assert_eq!(rig.writer.hold(Wait::No).map(drop), refused(BUSY));

    let answer = later(&rig.writer, take(Duration::from_secs(5)));

    assert!(answer.recv_timeout(NOT_YET).is_err());
    rig.advance(4999);
    assert!(answer.recv_timeout(NOT_YET).is_err());
    rig.advance(1);
    assert_eq!(answer.recv_timeout(WAIT).unwrap(), refused(BUSY));
}

#[test]
fn pos_a_waiting_hold_gets_the_lock_when_it_is_free() {
    let rig = Rig::idle();
    let held = rig.held();
    let answer = later(&rig.writer, take(Duration::from_secs(5)));
    assert!(answer.recv_timeout(NOT_YET).is_err());

    drop(held);

    assert_eq!(answer.recv_timeout(WAIT).unwrap(), Ok(()));
}

#[test]
fn neg_an_agent_that_ends_while_an_op_waits_answers_ended() {
    let rig = Rig::idle();
    let _held = rig.held();
    let answer = later(&rig.writer, take(Duration::from_secs(5)));
    assert!(answer.recv_timeout(NOT_YET).is_err());

    rig.terminal.end();

    let ended = refused(ConflictReason::Ended);
    assert_eq!(answer.recv_timeout(WAIT).unwrap(), ended);
}

#[test]
fn neg_nothing_is_done_for_an_agent_that_has_ended() {
    let rig = Rig::idle();
    let held = rig.held();
    let on = held.read().unwrap();
    // Also stale: the end is what is said.
    rig.advance(2000);

    rig.terminal.end();

    let why = refused::<()>(ConflictReason::Ended);
    assert_eq!(held.send(on, Stroke::Key(NamedKey::Up)), why);
    assert_eq!(held.read().map(drop), why);
    let looked = held.read_until(2, Duration::ZERO, |_| true);
    assert_eq!(looked.map(drop), why);
    assert_eq!(rig.writer.interrupt().map(drop), why);
    drop(held);
    assert_eq!(rig.writer.hold(Wait::No).map(drop), why);
    assert_eq!(rig.terminal.person_typed(b"x"), Err(TermIoError::Closed));
}

#[test]
fn neg_a_second_interrupt_is_stopping() {
    let rig = Rig::idle();
    let first = rig.writer.interrupt().unwrap();
    let second = rig.writer.interrupt().map(drop);
    assert_eq!(second, refused(ConflictReason::Stopping));
    // The interrupt slot is not the lock.
    drop(rig.held());

    drop(first);

    assert!(rig.writer.interrupt().is_ok());
}

#[test]
fn neg_the_21st_request_in_a_second_is_rate_limited_and_the_window_slides() {
    let rig = Rig::idle();
    let count = || rig.writer.count_request();
    for request in 0..20 {
        rig.advance(10);
        assert_eq!(count(), Ok(()), "request {request}");
    }
    assert_eq!(count(), Err(Refused::Rate));
    // The first request is now 999 ms old.
    rig.advance(809);
    assert_eq!(count(), Err(Refused::Rate));
    rig.advance(1);
    assert_eq!(count(), Ok(()));
    assert_eq!(count(), Err(Refused::Rate), "one slot only");
}

#[test]
fn neg_strokes_do_not_count_as_requests() {
    let rig = Rig::idle();
    for _ in 0..20 {
        rig.writer.count_request().unwrap();
    }
    let held = rig.held();
    for _ in 0..6 {
        let on = held.read().unwrap();
        assert_eq!(held.send(on, Stroke::Key(NamedKey::Up)), Ok(()));
        rig.log();
    }
    assert_eq!(rig.writer.count_request(), Err(Refused::Rate));
}

#[test]
fn pos_two_agents_do_not_share_lock_rate_or_gap() {
    let (one, other) = (Rig::idle(), Rig::idle());
    let _held = one.held();
    for _ in 0..20 {
        one.writer.count_request().unwrap();
    }
    let interrupt = one.writer.interrupt().unwrap();
    let on = interrupt.read().unwrap();
    interrupt.send(on, Stroke::Key(NamedKey::Escape)).unwrap();

    assert_eq!(other.writer.count_request(), Ok(()));
    assert_eq!(press(&other.writer, Stroke::Key(NamedKey::Up)), Ok(()));
    assert!(other.writer.interrupt().is_ok());
}

#[test]
fn neg_a_lock_holder_that_panics_frees_the_lock() {
    let rig = Rig::idle();
    let writer = Arc::clone(&rig.writer);
    let holder = thread::spawn(move || {
        let _held = writer.hold(Wait::No).unwrap();
        let _interrupt = writer.interrupt().unwrap();
        panic!("the holder broke");
    });
    assert!(holder.join().is_err());

    assert!(rig.writer.hold(Wait::No).is_ok());
    assert!(rig.writer.interrupt().is_ok());
}
