//! Output that has reached nika and that the newest reading does not show yet: no stroke that
//! could answer something goes out over it.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use super::*;
use crate::features::sessions::app::terminal::tests::start;
use crate::features::sessions::domain::terminal::fake::FakeScreen;

mod ending;

const ENTER: Stroke<'static> = Stroke::Key(NamedKey::Enter);
const BEGIN_FRAME: &[u8] = b"\x1b[?2026h";
const END_FRAME: &[u8] = b"\x1b[?2026l";
/// Output that draws nothing.
const NOTHING: &[u8] = b"\x1b[m";

type Answer = mpsc::Receiver<Result<(), Refused>>;

/// The real screen model, whose `feed` stays in its call while `shut`.
struct Slow {
    inner: Box<dyn ScreenModel>,
    shut: Arc<Shut>,
    inside: Arc<AtomicBool>,
}

impl ScreenModel for Slow {
    fn feed(&mut self, bytes: &[u8]) -> Output {
        self.inside.store(true, Ordering::SeqCst);
        self.shut.pass();
        self.inner.feed(bytes)
    }

    fn resize(&mut self, size: TermSize) {
        self.inner.resize(size);
    }

    fn reading(&self) -> Reading {
        self.inner.reading()
    }

    fn repaint(&self, view: View) -> Vec<u8> {
        self.inner.repaint(view)
    }

    fn in_frame(&self) -> bool {
        self.inner.in_frame()
    }
}

/// An idle rig and what stops its parser.
pub(super) struct Stuck {
    pub(super) rig: Rig,
    pub(super) parser: Arc<Shut>,
    inside: Arc<AtomicBool>,
}

impl Stuck {
    pub(super) fn new() -> Self {
        let parser = Arc::new(Shut::default());
        let inside = Arc::new(AtomicBool::new(false));
        let screen = Slow {
            inner: vt_screen(),
            shut: Arc::clone(&parser),
            inside: Arc::clone(&inside),
        };
        let rig = Rig::over(
            Box::new(screen),
            Setup::default(),
            Vec::new(),
            Waits::default(),
            None,
        );
        Self {
            rig,
            parser,
            inside,
        }
    }

    /// From now on the parser stays in its next `feed`.
    pub(super) fn stop(&self) {
        self.parser.set(true);
        self.inside.store(false, Ordering::SeqCst);
    }

    pub(super) fn wait_inside(&self) {
        until("the model is fed", || self.inside.load(Ordering::SeqCst));
    }
}

pub(super) fn prompt(rig: &Rig) {
    rig.act(Act::Scene(Scene::Prompt {
        question: "Enable bypass permissions?".to_owned(),
        options: vec!["Yes".to_owned(), "No".to_owned()],
    }));
}

/// Reads now; sends `stroke` on that reading once told to, on a thread of its own.
fn read_now_send_later(rig: &Rig, stroke: Stroke<'static>) -> (mpsc::Sender<()>, Answer) {
    let (read_done, was_read) = mpsc::channel();
    let (go, may_send) = mpsc::channel();
    let answer = later(&rig.writer, move |writer| {
        let held = writer.hold(Wait::No)?;
        let on = held.read()?;
        read_done.send(()).unwrap();
        may_send.recv_timeout(WAIT).unwrap();
        held.send(on, stroke)
    });
    was_read.recv_timeout(WAIT).unwrap();
    (go, answer)
}

/// The answer, while the writer's clock goes on: at the latest the reading gets too old.
fn as_time_passes(rig: &Rig, answer: &Answer) -> Result<(), Refused> {
    let asked = Instant::now();
    loop {
        if let Ok(answer) = answer.recv_timeout(NOT_YET * 5) {
            return answer;
        }
        assert!(asked.elapsed() < WAIT, "no answer");
        rig.advance(100);
    }
}

/// The send was refused for what had arrived, and nothing was written.
fn nothing_went_out(rig: &Rig, answer: Result<(), Refused>) {
    let late = [
        refused(ConflictReason::ScreenChanged),
        refused(ConflictReason::BypassPrompt),
    ];
    assert!(late.contains(&answer), "{answer:?}");
    assert_eq!(rig.sent(), b"");
}

#[test]
fn neg_a_prompt_that_has_just_arrived_takes_no_enter() {
    let rig = Rig::idle();
    let held = rig.held();
    let on = held.read().unwrap();

    prompt(&rig);
    let answer = held.send(on, ENTER);

    nothing_went_out(&rig, answer);
}

#[test]
fn neg_a_prompt_still_in_the_parse_queue_takes_no_enter() {
    let stuck = Stuck::new();
    let (go, answer) = read_now_send_later(&stuck.rig, ENTER);
    stuck.stop();
    stuck.rig.show(NOTHING);
    stuck.wait_inside();
    prompt(&stuck.rig);

    go.send(()).unwrap();

    assert!(answer.recv_timeout(NOT_YET * 3).is_err(), "it waits");
    stuck.parser.set(false);
    nothing_went_out(&stuck.rig, answer.recv_timeout(WAIT).unwrap());
}

/// The bytes have left the queue and the model has not taken them yet.
#[test]
fn neg_a_prompt_that_is_being_parsed_takes_no_enter() {
    let stuck = Stuck::new();
    let (go, answer) = read_now_send_later(&stuck.rig, ENTER);
    stuck.stop();
    prompt(&stuck.rig);
    stuck.wait_inside();

    go.send(()).unwrap();

    assert!(answer.recv_timeout(NOT_YET * 3).is_err(), "it waits");
    stuck.parser.set(false);
    nothing_went_out(&stuck.rig, answer.recv_timeout(WAIT).unwrap());
}

#[test]
fn neg_a_prompt_that_is_parsed_and_not_read_takes_no_enter() {
    let waits = Waits {
        quiet: Duration::from_millis(500),
        quiet_max: WAIT,
        ..Waits::default()
    };
    let rig = Rig::build(Setup::default(), Vec::new(), waits, None);
    let held = rig.held();
    let on = held.read().unwrap();
    prompt(&rig);
    until("the prompt is parsed", || rig.terminal.is_unread());

    let answer = held.send(on, ENTER);

    nothing_went_out(&rig, answer);
}

#[test]
fn neg_a_prompt_inside_an_open_frame_takes_no_enter() {
    let rig = Rig::idle();
    let (go, answer) = read_now_send_later(&rig, ENTER);
    rig.show(BEGIN_FRAME);
    prompt(&rig);

    go.send(()).unwrap();

    let answer = as_time_passes(&rig, &answer);
    nothing_went_out(&rig, answer);
}

/// The frame has drawn nothing yet: only the open frame holds the key back.
#[test]
fn neg_an_open_frame_holds_the_enter_until_it_closes() {
    let rig = Rig::idle();
    let (go, answer) = read_now_send_later(&rig, ENTER);
    rig.show(BEGIN_FRAME);

    go.send(()).unwrap();

    assert!(
        answer.recv_timeout(NOT_YET * 6).is_err(),
        "the frame is open"
    );
    assert_eq!(rig.sent(), b"");
    rig.show(END_FRAME);
    assert_eq!(answer.recv_timeout(WAIT).unwrap(), Ok(()));
    assert_eq!(rig.sent(), b"\r");
}

#[test]
fn neg_a_frame_that_stays_open_refuses_the_enter_when_the_reading_is_old() {
    let rig = Rig::idle();
    let (go, answer) = read_now_send_later(&rig, ENTER);
    rig.show(BEGIN_FRAME);
    go.send(()).unwrap();
    assert!(
        answer.recv_timeout(NOT_YET * 4).is_err(),
        "the frame is open"
    );

    rig.advance(1001);

    let answer = answer.recv_timeout(WAIT).unwrap();
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(rig.sent(), b"");
}

/// A terminal with no parser thread, its writer and the writer's clock.
fn unparsed(screen: FakeScreen) -> (Arc<Terminal>, Arc<GuardedWriter>, Arc<FakeClock>) {
    let no_parser = |name: String, body: Box<dyn FnOnce() + Send>| {
        if !name.starts_with("term-parse") {
            thread::spawn(body);
        }
        Ok(())
    };
    let id = AgentId::from_bytes([0x44; 8]);
    let terminal =
        Terminal::start_with(&id, Box::new(screen), Waits::default(), &no_parser).unwrap();
    let clock = Arc::new(FakeClock::new());
    let writer = GuardedWriter::new(Arc::clone(&terminal), Arc::clone(&clock) as Arc<dyn Clock>);
    (terminal, Arc::new(writer), clock)
}

/// The output stays in the queue: no other condition holds the Enter back.
#[test]
fn neg_output_that_no_parser_takes_gets_no_enter() {
    let (terminal, writer, clock) = unparsed(FakeScreen::default());
    let (read_done, was_read) = mpsc::channel();
    let (go, may_send) = mpsc::channel();
    let answer = later(&writer, move |writer| {
        let held = writer.hold(Wait::No)?;
        let on = held.read()?;
        read_done.send(()).unwrap();
        may_send.recv_timeout(WAIT).unwrap();
        held.send(on, ENTER)
    });
    was_read.recv_timeout(WAIT).unwrap();

    terminal.feed(b"Do you want to proceed?");
    go.send(()).unwrap();
    assert!(answer.recv_timeout(NOT_YET * 3).is_err(), "it waits");
    clock.advance(Duration::from_millis(1001));

    let answer = answer.recv_timeout(WAIT).unwrap();
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(terminal.unwritten(), 0);
    terminal.end();
}

/// A terminal with no parser thread: only a reading resizes the model.
#[test]
fn neg_a_resize_that_is_due_is_done_and_read_before_the_key() {
    let screen = FakeScreen::default();
    let record = screen.record();
    let (terminal, writer, _) = unparsed(screen);
    let held = writer.hold(Wait::No).unwrap();
    let on = held.read().unwrap();
    let size = TermSize::new(80, 24).unwrap();
    terminal.set_size(size);

    held.send(on, ENTER).unwrap();

    assert_eq!(read(&record).sizes.last(), Some(&size));
    terminal.end();
}

/// Output that the model is fed makes more output: the screen never shows all of it.
#[test]
fn neg_output_that_never_rests_is_refused_when_the_reading_is_old() {
    let program: Arc<OnceLock<Weak<Terminal>>> = Arc::default();
    let own = Arc::clone(&program);
    let screen = FakeScreen::default().on_feed(move |_| {
        thread::sleep(Duration::from_millis(1));
        if let Some(terminal) = own.get().and_then(Weak::upgrade) {
            terminal.feed(b".");
        }
    });
    let terminal = start(screen, Waits::default());
    let clock = Arc::new(FakeClock::new());
    let writer = GuardedWriter::new(Arc::clone(&terminal), Arc::clone(&clock) as Arc<dyn Clock>);
    let writer = Arc::new(writer);
    let (read_done, was_read) = mpsc::channel();
    let (go, may_send) = mpsc::channel();
    let answer = later(&writer, move |writer| {
        let held = writer.hold(Wait::No)?;
        let on = held.read()?;
        read_done.send(()).unwrap();
        may_send.recv_timeout(WAIT).unwrap();
        held.send(on, ENTER)
    });
    was_read.recv_timeout(WAIT).unwrap();
    program.set(Arc::downgrade(&terminal)).unwrap();
    terminal.feed(b".");
    go.send(()).unwrap();
    assert!(answer.recv_timeout(NOT_YET * 5).is_err(), "never rested");

    clock.advance(Duration::from_millis(1001));

    let answer = answer.recv_timeout(WAIT).unwrap();
    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(terminal.unwritten(), 0);
    assert!(writer.hold(Wait::No).is_ok(), "the lock is free");
    terminal.end();
}

#[test]
fn neg_a_paste_read_with_paste_mode_on_does_not_go_out_with_it_off() {
    let rig = Rig::idle();
    let held = rig.held();
    let on = held.read().unwrap();
    assert!(on.paste_mode);

    rig.show(b"\x1b[?2004l");
    let answer = held.send(on, Stroke::Paste("a\nb"));

    assert_eq!(answer, refused(ConflictReason::ScreenChanged));
    assert_eq!(rig.sent(), b"");
}

#[test]
fn pos_a_spinner_that_has_just_arrived_lets_the_enter_go_once() {
    let rig = Rig::idle();
    let held = rig.held();
    let on = held.read().unwrap();

    rig.act(Act::Busy(true));
    held.send(on, ENTER).unwrap();

    assert_eq!(rig.sent(), b"\r");
}

#[test]
fn pos_a_plain_key_and_a_persons_bytes_do_not_wait_for_the_screen() {
    let stuck = Stuck::new();
    let held = stuck.rig.held();
    let on = held.read().unwrap();
    stuck.stop();
    stuck.rig.show(NOTHING);
    stuck.wait_inside();
    stuck.rig.show(NOTHING);
    let sent = Instant::now();

    held.send(on, Stroke::Key(NamedKey::Up)).unwrap();
    let own = OwnStroke::of(Stroke::Key(NamedKey::Down)).unwrap();
    held.send_own(own).unwrap();
    stuck.rig.terminal.person_typed(b"x").unwrap();

    // The parser is still in its call: nothing has waited for it.
    assert!(sent.elapsed() < WAIT / 2, "waited for the screen");
    assert_eq!(stuck.rig.sent(), [UP, DOWN, b"x"].concat());
    stuck.parser.set(false);
}
