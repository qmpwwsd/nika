//! nika's own Escape waits for the newest screen, and an interrupt ends the typing it interrupts.

use super::behind::{Stuck, prompt};
use super::*;

const ESCAPE: Stroke<'static> = Stroke::Key(NamedKey::Escape);

fn plain(stroke: Stroke<'_>) -> OwnStroke<'_> {
    OwnStroke::of(stroke).expect("a plain stroke")
}

/// Interrupts through the slot, and lets the gap after the Escape pass.
fn interrupt(rig: &Rig) {
    let slot = rig.writer.interrupt().unwrap();
    slot.send(slot.read().unwrap(), ESCAPE).unwrap();
    drop(slot);
    rig.log();
    rig.advance(40);
}

/// `send` reads, a prompt arrives that the parser has not taken, and then it sends an Escape:
/// it waits, and in the end nothing has gone out.
fn waits_for_the_prompt(
    send: impl FnOnce(&GuardedWriter, &dyn Fn()) -> Result<(), Refused> + Send + 'static,
) {
    let stuck = Stuck::new();
    let (read_done, was_read) = mpsc::channel();
    let (go, may_send) = mpsc::channel::<()>();
    let answer = later(&stuck.rig.writer, move |writer| {
        send(writer, &|| {
            read_done.send(()).unwrap();
            may_send.recv_timeout(WAIT).unwrap();
        })
    });
    was_read.recv_timeout(WAIT).unwrap();
    stuck.stop();
    prompt(&stuck.rig);
    stuck.wait_inside();
    go.send(()).unwrap();

    assert!(answer.recv_timeout(NOT_YET * 3).is_err(), "it waits");
    stuck.parser.set(false);

    let answer = answer.recv_timeout(WAIT).unwrap();
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(stuck.rig.sent(), b"");
}

#[test]
fn neg_an_interrupts_escape_waits_for_a_prompt_that_no_reading_shows() {
    waits_for_the_prompt(|writer, between| {
        let slot = writer.interrupt()?;
        let on = slot.read()?;
        between();
        slot.send(on, ESCAPE)
    });
}

#[test]
fn neg_the_holders_escape_on_a_reading_waits_for_a_prompt_that_no_reading_shows() {
    waits_for_the_prompt(|writer, between| {
        let held = writer.hold(Wait::No)?;
        let on = held.read()?;
        between();
        held.send(on, ESCAPE)
    });
}

#[test]
fn pos_a_persons_own_escape_does_not_wait_for_the_screen() {
    let stuck = Stuck::new();
    let held = stuck.rig.held();
    stuck.stop();
    prompt(&stuck.rig);
    stuck.wait_inside();

    held.send_own(plain(ESCAPE)).unwrap();

    // The parser is still in its call: the Escape has not waited for it.
    assert_eq!(stuck.rig.sent(), ESC);
    stuck.parser.set(false);
}

#[test]
fn neg_after_an_interrupt_the_holder_sends_nothing_more() {
    let rig = Rig::new(Setup {
        busy: true,
        ..Setup::default()
    });
    let held = rig.held();
    held.send_own(plain(Stroke::Text("a"))).unwrap();

    interrupt(&rig);

    let own = held.send_own(plain(Stroke::Text("b")));
    assert_eq!(own, refused(ConflictReason::NotIdle));
    let on = held.read().unwrap();
    let answer = held.send(on, Stroke::Key(NamedKey::Enter));
    assert_eq!(answer, refused(ConflictReason::NotIdle));
    assert_eq!(rig.sent(), b"a\x1b");

    // Whoever takes the lock next types as before.
    drop(held);
    own_text(&rig, "c").unwrap();
    assert_eq!(rig.sent(), b"a\x1bc");
}

fn own_text(rig: &Rig, text: &str) -> Result<(), Refused> {
    own(&rig.writer, Stroke::Text(text))
}

#[test]
fn pos_an_escape_that_is_no_interrupt_ends_no_typing() {
    let rig = Rig::idle();
    let held = rig.held();

    held.send_own(plain(ESCAPE)).unwrap();
    rig.log();
    rig.advance(40);
    held.send(held.read().unwrap(), ESCAPE).unwrap();
    rig.log();
    rig.advance(40);
    rig.terminal.person_typed(ESC).unwrap();
    rig.log();
    rig.advance(40);

    held.send_own(plain(Stroke::Key(NamedKey::Up))).unwrap();
    assert_eq!(rig.sent(), b"\x1b\x1b\x1b\x1b[A");
}

fn busy() -> Rig {
    Rig::new(Setup {
        busy: true,
        ..Setup::default()
    })
}

#[test]
fn neg_typing_on_after_an_interrupt_takes_over_no_interrupt_before_it() {
    let rig = busy();
    let mut held = rig.held();
    // Someone else's, whole.
    interrupt(&rig);

    let slot = rig.writer.interrupt().unwrap();
    held.type_on_after(&slot);
    let on = slot.read().unwrap();
    slot.send(on, ESCAPE).unwrap();
    held.type_on_after(&slot);
    drop(slot);
    rig.log();
    rig.advance(40);

    let answer = held.send_own(plain(Stroke::Text("b")));
    assert_eq!(answer, refused(ConflictReason::NotIdle));
    assert_eq!(rig.sent(), b"\x1b\x1b");
}

#[test]
fn neg_typing_on_after_an_interrupt_of_another_writer_changes_nothing() {
    let (rig, other) = (busy(), busy());
    let mut held = rig.held();
    let slot = other.writer.interrupt().unwrap();
    slot.send(slot.read().unwrap(), ESCAPE).unwrap();

    held.type_on_after(&slot);

    held.send_own(plain(Stroke::Text("a"))).unwrap();
    rig.log();
    interrupt(&rig);
    // Both writers have now had one interrupt.
    held.type_on_after(&slot);
    let answer = held.send_own(plain(Stroke::Text("b")));
    assert_eq!(answer, refused(ConflictReason::NotIdle));
    assert_eq!(rig.sent(), b"a\x1b");
}

#[test]
fn pos_the_holder_types_on_after_each_escape_of_its_own_interrupt() {
    let rig = busy();
    let mut held = rig.held();
    let slot = rig.writer.interrupt().unwrap();
    for _ in 0..2 {
        slot.send(slot.read().unwrap(), ESCAPE).unwrap();
        rig.log();
        rig.advance(40);
        // To say it twice changes nothing.
        held.type_on_after(&slot);
        held.type_on_after(&slot);
    }
    drop(slot);

    held.send_own(plain(Stroke::Text("a"))).unwrap();
    assert_eq!(rig.sent(), b"\x1b\x1ba");
}

#[test]
fn pos_an_interrupts_escape_that_declines_a_question_needs_no_turn() {
    let rig = Rig::idle();
    rig.prompt("Do you want to proceed?");
    let slot = rig.writer.interrupt().unwrap();
    let on = slot.read().unwrap();
    assert!(!on.busy);

    slot.send(on, ESCAPE).unwrap();

    assert_eq!(rig.sent(), ESC);
}

#[test]
fn pos_the_holder_types_on_after_its_own_interrupt_and_stops_at_the_next() {
    let rig = Rig::new(Setup {
        busy: true,
        ..Setup::default()
    });
    let mut held = rig.held();
    let slot = rig.writer.interrupt().unwrap();
    slot.send(slot.read().unwrap(), ESCAPE).unwrap();

    held.type_on_after(&slot);

    drop(slot);
    rig.log();
    rig.advance(40);
    held.send_own(plain(Stroke::Text("a"))).unwrap();
    rig.log();
    interrupt(&rig);
    let answer = held.send_own(plain(Stroke::Text("b")));
    assert_eq!(answer, refused(ConflictReason::NotIdle));
    assert_eq!(rig.sent(), b"\x1ba\x1b");
}
