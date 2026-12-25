//! One test or more for each row of the gate: what stands between a check and its write.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::features::sessions::app::terminal::INPUT_QUEUE_MAX;
use crate::features::sessions::app::terminal::tests::start;
use crate::features::sessions::domain::terminal::fake::FakeScreen;

#[test]
fn neg_a_person_or_a_stop_cannot_come_between_check_and_write() {
    let rig = Rig::idle();
    let (done, others) = mpsc::channel();
    let writer = Arc::downgrade(&rig.writer);
    let first = AtomicBool::new(true);
    let checked = done.clone();
    rig.writer.hooks.in_gate(move || {
        let Some(writer) = writer.upgrade() else {
            return;
        };
        if !first.swap(false, Ordering::SeqCst) {
            return;
        }
        let (person, stop) = (checked.clone(), checked.clone());
        let typing = Arc::clone(&writer);
        thread::spawn(move || {
            typing.terminal().person_typed(b"x").unwrap();
            person.send("person")
        });
        thread::spawn(move || {
            let interrupt = writer.interrupt().unwrap();
            // The person's byte may make its reading stale.
            loop {
                let on = interrupt.read().unwrap();
                match interrupt.send(on, Stroke::Key(NamedKey::Escape)) {
                    Err(Refused::Why(ConflictReason::ScreenChanged)) => {}
                    answer => break answer.unwrap(),
                }
            }
            stop.send("stop")
        });
        thread::sleep(NOT_YET);
    });

    press(&rig.writer, Stroke::Key(NamedKey::Up)).unwrap();

    for _ in 0..2 {
        others.recv_timeout(WAIT).expect("both get through");
    }
    let sent = rig.sent();
    assert!(sent.starts_with(UP), "{} bytes", sent.len());
    assert_eq!(sent.len(), UP.len() + 2);
}

#[test]
fn neg_a_screen_that_changed_since_the_reading_stops_the_send() {
    let rig = Rig::idle();
    let held = rig.held();
    let on = held.read().unwrap();

    rig.prompt("Do you want to proceed?");

    let answer = held.send(on, Stroke::Key(NamedKey::Enter));
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(rig.log(), Vec::<Vec<u8>>::new());
}

/// The rows of a question step with its pointer on option `focus`.
fn question(focus: usize) -> Vec<u8> {
    let option = |n: usize, label: &str| {
        let pointer = if n == focus { '\u{276f}' } else { ' ' };
        format!("{pointer} {n}. {label}")
    };
    let line = "\u{2500}".repeat(120);
    let rows = [
        line.clone(),
        "\x1b[7m \u{2610} Project \x1b[0m".to_owned(),
        String::new(),
        "Which project should I open?".to_owned(),
        String::new(),
        option(1, "acme-api"),
        option(2, "web-shop"),
        option(3, "\x1b[2mType something.\x1b[0m"),
        line,
        "  4. Chat about this".to_owned(),
        String::new(),
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel".to_owned(),
    ];
    format!("\x1b[2J\x1b[H{}", rows.join("\r\n")).into_bytes()
}

#[test]
fn neg_a_dialog_whose_pointer_moved_since_the_reading_stops_the_send() {
    let rig = Rig::idle();
    rig.show(&question(1));
    rig.shows("the question is read", Reading::asks);
    let held = rig.held();
    let on = held.read().unwrap();
    assert!(matches!(
        on.ask,
        Some(crate::features::sessions::domain::reading::Ask::Dialog { .. })
    ));

    rig.show(&question(2));
    rig.shows("the pointer moved", |r| r.sig != on.sig);

    let answer = held.send(on, Stroke::Digit(1));
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn pos_a_spinner_since_the_reading_does_not_stop_the_send() {
    let rig = Rig::idle();
    let held = rig.held();
    let on = held.read().unwrap();

    rig.act(Act::Busy(true));
    rig.shows("the turn is read", |r| r.busy);

    held.send(on, Stroke::Key(NamedKey::Up)).unwrap();
    assert_eq!(rig.sent(), UP);
}

#[test]
fn neg_a_screen_that_is_lost_sends_nothing() {
    let terminal = start(FakeScreen::default().panic_on(b"boom"), Waits::default());
    let clock = Arc::new(FakeClock::new());
    let writer = GuardedWriter::new(Arc::clone(&terminal), clock);
    let held = writer.hold(Wait::No).unwrap();
    let on = held.read().unwrap();

    terminal.feed(b"boom");
    until("the screen is lost", || terminal.is_lost());

    let answer = held.send(on, Stroke::Key(NamedKey::Up));
    assert_eq!(answer, Err(Refused::Unavailable));
    assert_eq!(held.read().map(|_| ()), Err(Refused::Unavailable));
    assert_eq!(terminal.unwritten(), 0);
    terminal.end();
}

/// The program's writer is stopped in a write and the queue has room for two bytes more.
fn full_queue(rig: &Rig) {
    rig.shut.set(true);
    let fill = vec![b'a'; INPUT_QUEUE_MAX - 2];
    rig.terminal.type_raw(&Permit::for_test(), &fill).unwrap();
}

#[test]
fn neg_a_full_queue_is_waited_for_outside_the_gate_and_checked_again() {
    // A program that drops what it gets: the screen stays as it was.
    let full = Some(TermIoError::Full);
    let rig = Rig::build(Setup::default(), Vec::new(), Waits::default(), full);
    let (read_done, was_read) = mpsc::channel();
    let (go, may_send) = mpsc::channel();
    let answer = later(&rig.writer, move |writer| {
        let held = writer.hold(Wait::No)?;
        let on = held.read()?;
        read_done.send(()).unwrap();
        may_send.recv_timeout(WAIT).unwrap();
        held.send(on, Stroke::Key(NamedKey::Up))
    });
    was_read.recv_timeout(WAIT).unwrap();
    full_queue(&rig);
    go.send(()).unwrap();
    assert!(answer.recv_timeout(NOT_YET * 3).is_err(), "it waits");

    let typing = later(&rig.writer, |writer| writer.terminal().person_typed(b"x"));
    assert_eq!(typing.recv_timeout(WAIT).unwrap(), Ok(()));
    rig.shut.set(false);

    let answer = answer.recv_timeout(WAIT).unwrap();
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
}

/// The writer the table gives measures with the clock it was filed with.
#[test]
fn neg_a_send_that_waited_over_a_second_for_room_is_stale() {
    let full = Some(TermIoError::Full);
    let rig = Rig::build(Setup::default(), Vec::new(), Waits::default(), full);
    let sessions = crate::features::sessions::app::Sessions::new();
    let id = AgentId::from_bytes([0x33; 8]);
    let clock: Arc<dyn Clock> = rig.clock.clone();
    sessions.add_terminal(id.clone(), Arc::clone(&rig.terminal), clock);
    let writer = sessions.writer(&id).unwrap();
    let (read_done, was_read) = mpsc::channel();
    let (go, may_send) = mpsc::channel();
    let answer = later(&writer, move |writer| {
        let held = writer.hold(Wait::No)?;
        let on = held.read()?;
        read_done.send(()).unwrap();
        may_send.recv_timeout(WAIT).unwrap();
        held.send(on, Stroke::Key(NamedKey::Up))
    });
    was_read.recv_timeout(WAIT).unwrap();
    full_queue(&rig);
    go.send(()).unwrap();
    assert!(answer.recv_timeout(NOT_YET).is_err(), "it waits for room");

    rig.advance(1001);
    rig.shut.set(false);

    let answer = answer.recv_timeout(WAIT).unwrap();
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
}

#[test]
fn pos_a_send_goes_out_once_the_queue_has_room() {
    let full = Some(TermIoError::Full);
    let rig = Rig::build(Setup::default(), Vec::new(), Waits::default(), full);
    let held = rig.held();
    let on = held.read().unwrap();
    full_queue(&rig);
    let shut = Arc::clone(&rig.shut);
    let opener = thread::spawn(move || {
        thread::sleep(NOT_YET);
        shut.set(false);
    });

    assert_eq!(held.send(on, Stroke::Key(NamedKey::Up)), Ok(()));
    opener.join().unwrap();
}

#[test]
fn neg_a_queue_that_stays_full_is_unavailable() {
    // The hang limit is also the screen's: a short one loses it on a busy machine, and a lost
    // screen answers `Unavailable` for another reason.
    let rig = Rig::idle();
    let held = rig.held();
    let on = held.read().unwrap();
    full_queue(&rig);

    let answer = held.send(on, Stroke::Key(NamedKey::Up));

    assert_eq!(answer, Err(Refused::Unavailable));
    assert!(!rig.terminal.is_lost());
}

#[test]
fn neg_an_end_while_a_send_waits_for_room_answers_ended() {
    let rig = Rig::idle();
    let held = rig.held();
    let on = held.read().unwrap();
    full_queue(&rig);
    let terminal = Arc::clone(&rig.terminal);
    let ender = thread::spawn(move || {
        thread::sleep(NOT_YET);
        terminal.end();
    });

    let answer = held.send(on, Stroke::Key(NamedKey::Up));

    assert_eq!(answer, refused(ConflictReason::Ended));
    ender.join().unwrap();
}

/// The first write is swallowed: what a person types changes nothing on the screen, so only the
/// writer's count shows it.
fn swallowing() -> Rig {
    let quirks = vec![Quirk::Swallow { nth: 1 }];
    Rig::build(Setup::default(), quirks, Waits::default(), None)
}

#[test]
fn neg_a_persons_key_after_the_reading_stops_the_send() {
    let rig = swallowing();
    let held = rig.held();
    let on = held.read().unwrap();

    rig.terminal.person_typed(b"x").unwrap();
    rig.log();

    let answer = held.send(on, Stroke::Key(NamedKey::Enter));
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(rig.log(), [b"x".to_vec()]);
}

#[test]
fn neg_a_reading_from_before_nikas_own_stroke_is_stale() {
    let rig = swallowing();
    let held = rig.held();
    let (first, second) = (held.read().unwrap(), held.read().unwrap());

    held.send(first, Stroke::Key(NamedKey::Up)).unwrap();
    rig.log();

    let answer = held.send(second, Stroke::Key(NamedKey::Up));
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(rig.log(), [UP.to_vec()]);
}

#[test]
fn neg_a_person_who_types_while_the_screen_is_read_is_not_in_the_reading() {
    let rig = swallowing();
    let writer = Arc::downgrade(&rig.writer);
    rig.writer.hooks.stamped(move || {
        if let Some(writer) = writer.upgrade() {
            writer.terminal().person_typed(b"x").unwrap();
        }
    });
    let held = rig.held();

    let on = held.read().unwrap();

    let answer = held.send(on, Stroke::Key(NamedKey::Enter));
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(rig.log(), [b"x".to_vec()]);
}

#[test]
fn neg_a_reading_older_than_a_second_sends_nothing() {
    let rig = Rig::idle();
    let held = rig.held();
    let on = held.read().unwrap();
    rig.advance(1001);

    let answer = held.send(on, Stroke::Key(NamedKey::Up));

    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(rig.log(), Vec::<Vec<u8>>::new());
    let on = held.read().unwrap();
    rig.advance(1000);
    assert_eq!(held.send(on, Stroke::Key(NamedKey::Up)), Ok(()));
}

#[test]
fn neg_a_reading_of_another_terminal_sends_nothing() {
    let (seen, other) = (Rig::idle(), Rig::idle());
    let on = seen.held().read().unwrap();

    let answer = other.held().send(on, Stroke::Key(NamedKey::Up));

    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(other.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn neg_a_prompt_that_mentions_bypass_gets_no_answer_from_any_hand() {
    let rig = Rig::idle();
    rig.prompt("Turn on bypass permissions?");
    let why = refused(ConflictReason::BypassPrompt);
    let held = rig.held();
    for stroke in [Stroke::Key(NamedKey::Enter), Stroke::Digit(1)] {
        assert_eq!(held.send(held.read().unwrap(), stroke), why);
    }
    let interrupt = rig.writer.interrupt().unwrap();
    let on = interrupt.read().unwrap();
    assert_eq!(interrupt.send(on, Stroke::Key(NamedKey::BTab)), why);
    assert_eq!(rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn neg_a_full_width_digit_is_no_own_stroke_at_a_bypass_prompt() {
    let rig = Rig::idle();
    rig.prompt("Turn on bypass permissions?");
    let digit = Stroke::Text("\u{ff11}");

    assert!(OwnStroke::of(digit).is_none());
    let held = rig.held();
    let answer = held.send(held.read().unwrap(), digit);
    assert_eq!(answer, refused(ConflictReason::BypassPrompt));
    assert_eq!(rig.log(), Vec::<Vec<u8>>::new());
}

/// [`OwnStroke::of`] makes no answer; the gate asks the table all the same.
#[test]
fn neg_send_own_asks_the_table_too() {
    let rig = Rig::idle();
    let held = rig.held();

    let answer = held.send_own(OwnStroke(Stroke::Key(NamedKey::Enter)));

    assert_eq!(answer, Err(Refused::Unavailable));
    assert_eq!(rig.log(), Vec::<Vec<u8>>::new());
}

#[test]
fn neg_a_stroke_that_nika_does_not_send_writes_nothing() {
    let rig = Rig::idle();
    for stroke in [Stroke::Text("\r"), Stroke::Digit(10), Stroke::Paste("\r")] {
        assert_eq!(press(&rig.writer, stroke), Err(Refused::Unavailable));
    }
    assert_eq!(rig.log(), Vec::<Vec<u8>>::new());
}
