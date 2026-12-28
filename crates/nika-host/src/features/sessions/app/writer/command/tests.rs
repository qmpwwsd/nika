//! What `type_command` sends and when it sends nothing. The program is the key-driven machine of
//! the writer's rig; time is the test clock, which goes on while a command is typed.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use fake_claude::machine::{Act, Quirk, Scene, Setup, Vim};
use nika_kernel::error::ConflictReason;

use super::super::tests::{ESC, Rig, WAIT};
use super::{Untyped, own_start, type_command};
use crate::compose::test_screens::vt_screen;
use crate::features::sessions::app::terminal::Waits;
use crate::features::sessions::app::terminal::tests::until;
use crate::features::sessions::app::writer::{Editor, Wait};
use crate::features::sessions::domain::reading::{BoxText, Reading, idle_reading};
use crate::features::sessions::domain::refused::Refused;
use crate::features::sessions::domain::terminal::fake::read;
use crate::features::sessions::domain::terminal::{
    Output, ScreenModel, TermSize, TerminalSink, View,
};

mod checks;
mod cleanup;
mod echo;
mod rulings;
mod unread;
mod vim;

const SLASH: &[u8] = b"/";
const EXIT: &[u8] = b"exit";
const WHOLE: &[u8] = b"/exit";
const ENTER: &[u8] = b"\r";
const CU: &[u8] = b"\x15";
const I: &[u8] = b"i";

fn log(rig: &Rig) -> Vec<Vec<u8>> {
    rig.log()
}

fn keys(writes: &[&[u8]]) -> Vec<Vec<u8>> {
    writes.iter().map(|write| write.to_vec()).collect()
}

fn vim(mode: Vim) -> Setup {
    Setup {
        vim: mode,
        ..Setup::default()
    }
}

fn draft(text: &str) -> Setup {
    Setup {
        draft: text.to_owned(),
        ..Setup::default()
    }
}

fn quirky(setup: Setup, quirks: Vec<Quirk>) -> Rig {
    Rig::build(setup, quirks, Waits::default(), None)
}

/// A rig whose program and screen are both `cols` wide.
fn narrow(cols: u16, setup: Setup) -> Rig {
    let rig = Rig::new(Setup { cols, ..setup });
    rig.terminal.set_size(TermSize::new(cols, 40).unwrap());
    rig.act(Act::Busy(false));
    rig
}

fn swallow(nth: usize) -> Quirk {
    Quirk::Swallow { nth }
}

fn then(nth: usize, act: Act) -> Quirk {
    Quirk::Then { nth, act }
}

fn typed(text: &str) -> Act {
    Act::Type(text.to_owned())
}

fn prompt() -> Act {
    Act::Scene(Scene::Prompt {
        question: "Do you want to proceed?".to_owned(),
        options: vec!["Yes".to_owned(), "No".to_owned()],
    })
}

type Look = fn(&Reading) -> Result<(), Refused>;

#[expect(
    clippy::unnecessary_wraps,
    reason = "a `Look` is a check that may refuse"
)]
fn any(_: &Reading) -> Result<(), Refused> {
    Ok(())
}

fn no(_: &Reading) -> Result<(), Refused> {
    Err(Refused::Why(ConflictReason::PromptOpen))
}

/// Types `command` under the agent's lock on a thread of its own, while the test clock goes on
/// in small steps.
fn run_with(rig: &Rig, command: &str, last: Look) -> Result<(), Untyped> {
    let (done, answer) = mpsc::channel();
    let (writer, command) = (Arc::clone(&rig.writer), command.to_owned());
    thread::spawn(move || {
        let held = writer.hold(Wait::No).unwrap();
        done.send(type_command(&held, &command, &last))
    });
    let since = Instant::now();
    loop {
        if let Ok(answer) = answer.recv_timeout(Duration::from_millis(5)) {
            return answer;
        }
        assert!(since.elapsed() < WAIT, "no answer");
        rig.advance(5);
    }
}

fn run(rig: &Rig) -> Result<(), Untyped> {
    run_with(rig, "/exit", any)
}

fn untyped(why: ConflictReason, left: bool) -> Result<(), Untyped> {
    Err(Untyped {
        why: Refused::Why(why),
        left,
    })
}

/// The real screen model with its reading changed.
struct Tweaked {
    inner: Box<dyn ScreenModel>,
    tweak: fn(&mut Reading),
}

impl ScreenModel for Tweaked {
    fn feed(&mut self, bytes: &[u8]) -> Output {
        self.inner.feed(bytes)
    }

    fn resize(&mut self, size: TermSize) {
        self.inner.resize(size);
    }

    fn reading(&self) -> Reading {
        let mut reading = self.inner.reading();
        (self.tweak)(&mut reading);
        reading
    }

    fn repaint(&self, view: View) -> Vec<u8> {
        self.inner.repaint(view)
    }

    fn in_frame(&self) -> bool {
        self.inner.in_frame()
    }
}

fn tweaked(quirks: Vec<Quirk>, tweak: fn(&mut Reading)) -> Rig {
    let screen = Box::new(Tweaked {
        inner: vt_screen(),
        tweak,
    });
    Rig::over(screen, Setup::default(), quirks, Waits::default(), None)
}

/// Runs `call` with the number of the reading, from 1, right after each reading of `rig`.
fn at_reading(rig: &Rig, call: impl Fn(usize, &Rig2) + Send + Sync + 'static) {
    let other = Rig2 {
        writer: Arc::downgrade(&rig.writer),
        terminal: Arc::downgrade(&rig.terminal),
        machine: Arc::clone(&rig.machine),
    };
    let readings = AtomicUsize::new(0);
    rig.writer
        .hooks
        .taken(move || call(readings.fetch_add(1, Ordering::SeqCst) + 1, &other));
}

/// What a hook reaches of the rig.
struct Rig2 {
    writer: std::sync::Weak<crate::features::sessions::app::writer::GuardedWriter>,
    terminal: std::sync::Weak<crate::features::sessions::app::terminal::Terminal>,
    machine: Arc<std::sync::Mutex<fake_claude::machine::Machine>>,
}

impl Rig2 {
    fn act(&self, act: Act) {
        let drawn = read(&self.machine).act(act);
        self.terminal.upgrade().unwrap().feed(&drawn);
    }

    /// Shows what a `Late` quirk kept back.
    fn late(&self) {
        let drawn = read(&self.machine).late();
        self.terminal.upgrade().unwrap().feed(&drawn);
    }

    /// A write of a person that changes nothing on the screen: the reading is stale after it.
    fn person(&self) {
        self.terminal.upgrade().unwrap().person_typed(b"").unwrap();
    }

    /// Sends the Escape of an interrupt and gives the slot back.
    fn interrupt(&self) {
        use crate::features::sessions::app::writer::Hands;
        use crate::features::sessions::domain::press::{NamedKey, Stroke};
        let writer = self.writer.upgrade().unwrap();
        let interrupt = writer.interrupt().unwrap();
        let on = interrupt.read().unwrap();
        interrupt.send(on, Stroke::Key(NamedKey::Escape)).unwrap();
    }
}

// The table of the brief.

#[test]
fn pos_a_plain_box_gets_slash_then_the_rest_then_enter() {
    let rig = Rig::idle();

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT, ENTER]));
    assert!(read(&rig.machine).exited());
    assert_eq!(read(&rig.machine).unhandled(), &[] as &[Vec<u8>]);
    assert_eq!(rig.writer.editor(), Editor::Plain);
}

#[test]
fn pos_vim_normal_gets_i_first() {
    let rig = Rig::new(vim(Vim::Normal));
    rig.writer.learned(Editor::Vim);

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(log(&rig), keys(&[I, WHOLE, ENTER]));
}

#[test]
fn pos_vim_insert_gets_the_whole_command() {
    let rig = Rig::new(vim(Vim::Insert));

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(log(&rig), keys(&[WHOLE, ENTER]));
    assert_eq!(rig.writer.editor(), Editor::Vim);
}

#[test]
fn pos_a_history_search_is_left_with_escape_then_i() {
    let rig = Rig::new(vim(Vim::Normal));

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(log(&rig), keys(&[SLASH, ESC, I, WHOLE, ENTER]));
    assert_eq!(read(&rig.machine).unhandled(), &[] as &[Vec<u8>]);
    assert_eq!(rig.writer.editor(), Editor::Vim);
}

#[test]
fn neg_a_box_that_shows_the_text_late_gets_no_enter_before() {
    let rig = quirky(Setup::default(), vec![Quirk::Late { nth: 2 }]);
    let (terminal, machine) = (rig.terminal.clone(), rig.machine.clone());
    let late = thread::spawn(move || {
        until("the rest is typed", || read(&machine).log().len() == 2);
        thread::sleep(Duration::from_millis(100));
        let early = read(&machine).log().len();
        let drawn = read(&machine).late();
        terminal.feed(&drawn);
        early
    });

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(late.join().unwrap(), 2, "no Enter before the echo");
    assert_eq!(log(&rig), keys(&[SLASH, EXIT, ENTER]));
}

#[test]
fn neg_a_box_with_text_or_unreadable_gets_nothing() {
    let unreadable = tweaked(Vec::new(), |reading| {
        reading
            .input
            .iter_mut()
            .for_each(|b| b.text = BoxText::Unreadable);
    });
    let shell = tweaked(Vec::new(), |reading| {
        reading.input.iter_mut().for_each(|b| b.shell = true);
    });
    let cases = [
        (
            Rig::new(draft("half-written note")),
            ConflictReason::InputNotEmpty,
        ),
        (
            Rig::new(draft("\nsecond line")),
            ConflictReason::InputNotEmpty,
        ),
        (unreadable, ConflictReason::InputUnreadable),
        (shell, ConflictReason::InputUnreadable),
    ];
    for (rig, why) in cases {
        assert_eq!(run(&rig), untyped(why, false));
        assert_eq!(log(&rig), keys(&[]));
    }
}

#[test]
fn neg_a_screen_without_a_box_gets_nothing() {
    let prompted = Rig::idle();
    prompted.prompt("Do you want to proceed?");
    let below = Rig::new(Setup {
        scene: Scene::Rows {
            above: Vec::new(),
            footer: vec!["\u{2500}".repeat(120), "  status".to_owned()],
        },
        ..Setup::default()
    });
    for rig in [prompted, below] {
        assert_eq!(run(&rig), untyped(ConflictReason::InputUnreadable, false));
        assert_eq!(log(&rig), keys(&[]));
    }
}

#[test]
fn neg_a_question_beside_an_empty_box_gets_nothing() {
    let rig = tweaked(Vec::new(), |reading| {
        reading.ask = Some(crate::features::sessions::domain::reading::Ask::Confirm);
    });

    assert_eq!(run(&rig), untyped(ConflictReason::PromptOpen, false));

    assert_eq!(log(&rig), keys(&[]));
}

#[test]
fn neg_a_text_that_is_no_slash_command_gets_nothing() {
    let rig = Rig::idle();

    let refused = Err(Untyped {
        why: Refused::Unavailable,
        left: false,
    });
    assert_eq!(run_with(&rig, "plain words", any), refused);

    assert_eq!(log(&rig), keys(&[]));
}

#[test]
fn pos_a_lone_slash_is_typed_once() {
    let rig = Rig::idle();

    assert_eq!(run_with(&rig, "/", any), Ok(()));

    assert_eq!(log(&rig), keys(&[SLASH, ENTER]));
}

#[test]
fn pos_a_placeholder_is_an_empty_box() {
    let rig = Rig::new(Setup {
        ghost: Some("Try \"fix lint errors\"".to_owned()),
        ..Setup::default()
    });

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT, ENTER]));
}

#[test]
fn pos_twenty_requests_in_the_same_second_do_not_stop_the_command_half_way() {
    let rig = Rig::idle();
    at_reading(&rig, |n, rig| {
        if n == 1 {
            let writer = rig.writer.upgrade().unwrap();
            for _ in 0..20 {
                writer.count_request().unwrap();
            }
            assert_eq!(writer.count_request(), Err(Refused::Rate));
        }
    });

    assert_eq!(run(&rig), Ok(()));

    assert_eq!(log(&rig), keys(&[SLASH, EXIT, ENTER]));
}
