//! The gap after an Escape, the interrupt and the undo hold, on the test clock.

use super::*;

/// Watches that `answer` does not come before the clock reaches 40 ms.
fn after_the_gap(rig: &Rig, answer: &mpsc::Receiver<Result<(), Refused>>) {
    assert!(answer.recv_timeout(NOT_YET).is_err(), "at 0 ms");
    rig.advance(39);
    assert!(answer.recv_timeout(NOT_YET).is_err(), "at 39 ms");
    rig.advance(1);
    assert_eq!(answer.recv_timeout(WAIT).unwrap(), Ok(()));
}

/// An Up on a thread of its own: a send that waits for the test clock would never return.
fn press_in_time(rig: &Rig) -> Result<(), Refused> {
    let answer = later(&rig.writer, |w| press(w, Stroke::Key(NamedKey::Up)));
    answer.recv_timeout(WAIT).expect("the send answers")
}

#[test]
fn pos_a_held_waits_out_its_own_escape() {
    let rig = Rig::idle();
    press(&rig.writer, Stroke::Key(NamedKey::Escape)).unwrap();
    rig.log();

    let answer = later(&rig.writer, |w| press(w, Stroke::Key(NamedKey::Down)));

    after_the_gap(&rig, &answer);
    assert_eq!(rig.sent(), [ESC, DOWN].concat());
}

#[test]
fn pos_a_send_after_the_users_escape_waits_out_the_gap() {
    let rig = Rig::idle();
    own(&rig.writer, Stroke::Key(NamedKey::Escape)).unwrap();
    rig.log();

    let answer = later(&rig.writer, |w| own(w, Stroke::Text("a")));

    after_the_gap(&rig, &answer);
    assert_eq!(rig.sent(), [ESC, b"a"].concat());
}

/// An Escape that waits in the queue would reach the program in one read with what follows it.
#[test]
fn neg_the_gap_of_an_escape_begins_when_it_is_written() {
    let rig = Rig::idle();
    rig.shut.set(true);
    own(&rig.writer, Stroke::Key(NamedKey::Escape)).unwrap();
    rig.advance(41);

    let answer = later(&rig.writer, |w| own(w, Stroke::Text("b")));

    assert!(answer.recv_timeout(NOT_YET).is_err(), "not written yet");
    rig.shut.set(false);
    until("the Escape is written", || rig.terminal.unwritten() == 0);
    after_the_gap(&rig, &answer);
    assert_eq!(rig.log(), [ESC.to_vec(), b"b".to_vec()]);
}

#[test]
fn neg_an_interrupts_gap_begins_when_its_escape_is_written() {
    let rig = Rig::idle();
    let interrupt = rig.writer.interrupt().unwrap();
    let on = interrupt.read().unwrap();
    rig.shut.set(true);
    interrupt.send(on, Stroke::Key(NamedKey::Escape)).unwrap();
    drop(interrupt);
    rig.advance(41);
    let up = |w: &GuardedWriter| own(w, Stroke::Key(NamedKey::Up));

    let answer = later(&rig.writer, up).recv_timeout(WAIT).unwrap();

    assert_eq!(answer, refused(ConflictReason::NotIdle));
    rig.shut.set(false);
    until("the Escape is written", || rig.terminal.unwritten() == 0);
    rig.advance(40);
    assert_eq!(up(&rig.writer), Ok(()));
}

#[test]
fn neg_a_stroke_behind_an_escape_that_is_never_written_is_unavailable() {
    let waits = Waits {
        hang: Duration::from_millis(500),
        ..Waits::default()
    };
    let rig = Rig::build(Setup::default(), Vec::new(), waits, None);
    rig.shut.set(true);
    own(&rig.writer, Stroke::Key(NamedKey::Escape)).unwrap();

    let answer = later(&rig.writer, |w| own(w, Stroke::Text("b")));

    let answer = answer.recv_timeout(WAIT).unwrap();
    assert_eq!(answer, Err(Refused::Unavailable));
    assert_eq!(rig.terminal.unwritten(), 1);
}

#[test]
fn neg_nikas_stroke_waits_out_a_persons_own_escape() {
    let rig = Rig::idle();
    rig.terminal.person_typed(b"a\x1b").unwrap();
    rig.log();

    let answer = later(&rig.writer, |w| own(w, Stroke::Text("b")));

    after_the_gap(&rig, &answer);
    assert_eq!(rig.log(), [b"a\x1b".to_vec(), b"b".to_vec()]);
}

#[test]
fn pos_a_person_never_waits_for_an_escape() {
    let rig = Rig::idle();
    rig.shut.set(true);
    own(&rig.writer, Stroke::Key(NamedKey::Escape)).unwrap();

    let answer = later(&rig.writer, |w| {
        w.terminal().person_typed(b"\x1b")?;
        w.terminal().person_typed(b"x")
    });

    assert_eq!(answer.recv_timeout(NOT_YET).unwrap(), Ok(()));
}

#[test]
fn pos_an_interrupt_waits_out_its_own_escape() {
    let rig = Rig::idle();
    let escape = |writer: &GuardedWriter| {
        let interrupt = writer.interrupt()?;
        let on = interrupt.read()?;
        interrupt.send(on, Stroke::Key(NamedKey::Escape))
    };
    escape(&rig.writer).unwrap();
    rig.log();

    let answer = later(&rig.writer, escape);

    after_the_gap(&rig, &answer);
}

#[test]
fn neg_no_key_goes_out_while_an_interrupt_runs_or_40_ms_after_its_escape() {
    let rig = Rig::idle();
    let why = refused::<()>(ConflictReason::NotIdle);
    let interrupt = rig.writer.interrupt().unwrap();
    assert_eq!(press(&rig.writer, Stroke::Key(NamedKey::Up)), why);
    assert_eq!(own(&rig.writer, Stroke::Key(NamedKey::Up)), why);

    let on = interrupt.read().unwrap();
    interrupt.send(on, Stroke::Key(NamedKey::Escape)).unwrap();
    drop(interrupt);
    rig.log();

    rig.advance(39);
    assert_eq!(press_in_time(&rig), why);
    let owned = later(&rig.writer, |w| own(w, Stroke::Key(NamedKey::Up)));
    assert_eq!(owned.recv_timeout(WAIT).unwrap(), why);
    rig.advance(1);
    assert_eq!(press(&rig.writer, Stroke::Key(NamedKey::Up)), Ok(()));
    assert_eq!(rig.sent(), [ESC, UP].concat());
}

#[test]
fn pos_an_interrupt_that_pressed_nothing_leaves_no_gap() {
    let (rig, other) = (Rig::idle(), Rig::idle());
    drop(rig.writer.interrupt().unwrap());
    assert_eq!(press(&rig.writer, Stroke::Key(NamedKey::Up)), Ok(()));
    let _running = rig.writer.interrupt().unwrap();
    assert_eq!(press(&other.writer, Stroke::Key(NamedKey::Up)), Ok(()));
}

#[test]
fn neg_an_escape_that_the_program_refused_still_starts_the_gap() {
    let full = Some(TermIoError::Full);
    let rig = Rig::build(Setup::default(), Vec::new(), Waits::default(), full);
    let interrupt = rig.writer.interrupt().unwrap();
    let on = interrupt.read().unwrap();
    interrupt.send(on, Stroke::Key(NamedKey::Escape)).unwrap();
    drop(interrupt);

    assert_eq!(press_in_time(&rig), refused(ConflictReason::NotIdle));
    until("the Escape is dropped", || rig.terminal.unwritten() == 0);
    rig.advance(40);
    assert_eq!(press_in_time(&rig), Ok(()));
}

#[test]
fn neg_send_own_is_refused_while_an_interrupt_runs_and_after_the_end() {
    let rig = Rig::idle();
    let held = rig.held();
    let up = || OwnStroke::of(Stroke::Key(NamedKey::Up)).unwrap();
    let interrupt = rig.writer.interrupt().unwrap();
    assert_eq!(held.send_own(up()), refused(ConflictReason::NotIdle));
    drop(interrupt);

    rig.terminal.end();

    assert_eq!(held.send_own(up()), refused(ConflictReason::Ended));
}

#[test]
fn pos_the_users_escape_passes_in_the_undo_hold() {
    let rig = Rig::idle();
    rig.writer.hold_undo();

    own(&rig.writer, Stroke::Key(NamedKey::Escape)).unwrap();

    rig.log();
    rig.advance(40);
    let answer = press(&rig.writer, Stroke::Key(NamedKey::Escape));
    assert_eq!(answer, refused(ConflictReason::SurveyUndo));
    assert_eq!(rig.sent(), ESC);
}

#[test]
fn neg_an_escape_in_the_undo_hold_is_survey_undo_and_another_key_goes() {
    let rig = Rig::idle();
    let why = refused::<()>(ConflictReason::SurveyUndo);
    rig.writer.hold_undo();
    let escape = Stroke::Key(NamedKey::Escape);

    assert_eq!(press(&rig.writer, escape), why);
    let interrupt = rig.writer.interrupt().unwrap();
    assert_eq!(interrupt.send(interrupt.read().unwrap(), escape), why);
    drop(interrupt);
    assert_eq!(press(&rig.writer, Stroke::Key(NamedKey::Up)), Ok(()));

    rig.advance(3999);
    assert_eq!(press(&rig.writer, escape), why);
    rig.advance(1);
    assert_eq!(press(&rig.writer, escape), Ok(()));
}
