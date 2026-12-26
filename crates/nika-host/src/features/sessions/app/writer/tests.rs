//! The rig of the writer's tests: a real terminal over the real screen model, whose program is
//! the key-driven machine of `fake-claude`. Time is the test clock.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak, mpsc};
use std::thread;
use std::time::Duration;

use fake_claude::machine::{Act, Machine, Quirk, Scene, Setup};
use nika_kernel::error::ConflictReason;
use nika_kernel::ids::AgentId;

use super::*;
use crate::compose::test_screens::vt_screen;
use crate::features::sessions::app::terminal::tests::until;
use crate::features::sessions::app::terminal::{Terminal, Waits};
use crate::features::sessions::domain::reading::Reading;
use crate::features::sessions::domain::terminal::fake::{FakeResize, PortRecord, read};
use crate::features::sessions::domain::terminal::{
    Output, ScreenModel, TermInput, TermIoError, TermSize, TerminalSink, View,
};
use crate::shared::clock::FakeClock;

mod behind;
mod gate;
mod interrupts;
mod locks;
mod models;
mod timing;

/// How long a call is watched that must not return.
pub(super) const NOT_YET: Duration = Duration::from_millis(100);

/// The longest a call that must return is waited for.
pub(super) const WAIT: Duration = Duration::from_secs(5);

pub(super) const UP: &[u8] = b"\x1b[A";
pub(super) const DOWN: &[u8] = b"\x1b[B";
pub(super) const ESC: &[u8] = b"\x1b";

pub(super) fn refused<T>(why: ConflictReason) -> Result<T, Refused> {
    Err(Refused::Why(why))
}

/// Holds the program's reads while it is shut.
#[derive(Default)]
pub(super) struct Shut {
    shut: Mutex<bool>,
    opened: Condvar,
}

impl Shut {
    pub(super) fn set(&self, shut: bool) {
        *read(&self.shut) = shut;
        self.opened.notify_all();
    }

    /// Returns once it is open, or after [`WAIT`].
    pub(super) fn pass(&self) {
        let waited = self
            .opened
            .wait_timeout_while(read(&self.shut), WAIT, |shut| *shut);
        drop(waited);
    }
}

/// The machine as the program: it takes a write and draws.
struct Program {
    machine: Arc<Mutex<Machine>>,
    terminal: Weak<Terminal>,
    shut: Arc<Shut>,
    refusal: Option<TermIoError>,
}

impl TermInput for Program {
    fn write(&mut self, bytes: &[u8]) -> Result<(), TermIoError> {
        self.shut.pass();
        if let Some(refusal) = self.refusal {
            return Err(refusal);
        }
        let drawn = read(&self.machine).input(bytes);
        if let Some(terminal) = self.terminal.upgrade() {
            terminal.feed(&drawn);
        }
        Ok(())
    }
}

/// The tests of the `control` feature drive their ops over the same rig.
pub(crate) struct Rig {
    pub(crate) terminal: Arc<Terminal>,
    pub(super) writer: Arc<GuardedWriter>,
    pub(crate) clock: Arc<FakeClock>,
    pub(crate) machine: Arc<Mutex<Machine>>,
    pub(super) shut: Arc<Shut>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.shut.set(false);
        self.terminal.end();
    }
}

impl Rig {
    pub(crate) fn new(setup: Setup) -> Self {
        Self::build(setup, Vec::new(), Waits::default(), None)
    }

    pub(crate) fn build(
        setup: Setup,
        quirks: Vec<Quirk>,
        waits: Waits,
        refusal: Option<TermIoError>,
    ) -> Self {
        Self::over(vt_screen(), setup, quirks, waits, refusal)
    }

    /// [`build`](Self::build) with `screen` as the terminal's model.
    pub(super) fn over(
        screen: Box<dyn ScreenModel>,
        setup: Setup,
        quirks: Vec<Quirk>,
        waits: Waits,
        refusal: Option<TermIoError>,
    ) -> Self {
        let id = AgentId::from_bytes([0x11; 8]);
        let terminal = Terminal::start(&id, screen, waits).unwrap();
        let machine = Arc::new(Mutex::new(Machine::new(setup, quirks)));
        let shut = Arc::new(Shut::default());
        let program = Program {
            machine: Arc::clone(&machine),
            terminal: Arc::downgrade(&terminal),
            shut: Arc::clone(&shut),
            refusal,
        };
        let ports = Arc::new(Mutex::new(PortRecord::default()));
        terminal.connect(Box::new(program), Box::new(FakeResize::new(&ports)));
        let drawn = read(&machine).draw();
        terminal.feed(&drawn);
        let clock = Arc::new(FakeClock::new());
        let writer = Arc::new(GuardedWriter::new(
            Arc::clone(&terminal),
            Arc::clone(&clock) as Arc<dyn Clock>,
        ));
        Self {
            terminal,
            writer,
            clock,
            machine,
            shut,
        }
    }

    pub(crate) fn idle() -> Self {
        Self::new(Setup::default())
    }

    pub(super) fn held(&self) -> Held<'_> {
        self.writer.hold(Wait::No).unwrap()
    }

    pub(crate) fn act(&self, act: Act) {
        let drawn = read(&self.machine).act(act);
        self.terminal.feed(&drawn);
    }

    /// Feeds `bytes` as output of the program.
    pub(super) fn show(&self, bytes: &[u8]) {
        self.terminal.feed(bytes);
    }

    pub(crate) fn advance(&self, millis: u64) {
        self.clock.advance(Duration::from_millis(millis));
    }

    /// Waits until the screen read last holds `wanted`.
    pub(crate) fn shows(&self, what: &str, wanted: impl Fn(&Reading) -> bool) {
        until(what, || self.terminal.last().is_some_and(|r| wanted(&r)));
    }

    /// Every write the program got, after all that was queued has reached it.
    pub(crate) fn log(&self) -> Vec<Vec<u8>> {
        until("the input is written", || self.terminal.unwritten() == 0);
        read(&self.machine).log().to_vec()
    }

    pub(super) fn sent(&self) -> Vec<u8> {
        self.log().concat()
    }

    /// Runs `call` with the number of the reading, from 1, right after each reading that a stroke
    /// of `writer` may rest on. What it returns happens on the screen before the stroke.
    pub(crate) fn after_readings(
        &self,
        writer: &GuardedWriter,
        call: impl Fn(usize) -> Option<Act> + Send + Sync + 'static,
    ) {
        let (terminal, machine) = (Arc::downgrade(&self.terminal), Arc::clone(&self.machine));
        let readings = AtomicUsize::new(0);
        writer.hooks.taken(move || {
            let act = call(readings.fetch_add(1, Ordering::SeqCst) + 1);
            if let (Some(act), Some(terminal)) = (act, terminal.upgrade()) {
                let drawn = read(&machine).act(act);
                terminal.feed(&drawn);
            }
        });
    }

    /// A permission prompt in the place of the box, once the screen shows it.
    pub(crate) fn prompt(&self, question: &str) {
        self.act(Act::Scene(Scene::Prompt {
            question: question.to_owned(),
            options: vec!["Yes".to_owned(), "No".to_owned()],
        }));
        self.shows("the prompt is read", Reading::asks);
    }
}

/// Runs `call` on a thread of its own; the answer comes through the channel.
pub(super) fn later<T: Send + 'static>(
    writer: &Arc<GuardedWriter>,
    call: impl FnOnce(&GuardedWriter) -> T + Send + 'static,
) -> mpsc::Receiver<T> {
    let (done, answer) = mpsc::channel();
    let writer = Arc::clone(writer);
    thread::spawn(move || done.send(call(&writer)));
    answer
}

/// Takes the lock, reads and sends one stroke.
pub(super) fn press(writer: &GuardedWriter, stroke: Stroke<'_>) -> Result<(), Refused> {
    let held = writer.hold(Wait::No)?;
    let on = held.read()?;
    held.send(on, stroke)
}

/// Sends a stroke of the user's own.
pub(super) fn own(writer: &GuardedWriter, stroke: Stroke<'_>) -> Result<(), Refused> {
    let held = writer.hold(Wait::No)?;
    held.send_own(OwnStroke::of(stroke).expect("a plain stroke"))
}

#[test]
fn pos_a_key_goes_out_as_its_bytes_in_one_write() {
    let rig = Rig::idle();
    press(&rig.writer, Stroke::Key(NamedKey::Up)).unwrap();
    assert_eq!(rig.log(), [UP.to_vec()]);
}

#[test]
fn pos_a_digit_a_text_and_a_paste_go_out_as_one_write_each() {
    let rig = Rig::idle();
    let strokes = [Stroke::Digit(2), Stroke::Text("ab"), Stroke::Paste("a\nb")];
    for stroke in strokes {
        press(&rig.writer, stroke).unwrap();
        rig.log();
    }
    let paste = b"\x1b[200~a\nb\x1b[201~".to_vec();
    assert_eq!(rig.log(), [b"2".to_vec(), b"ab".to_vec(), paste]);
}

#[test]
fn neg_an_answer_is_never_an_own_stroke() {
    let answers = [
        Stroke::Key(NamedKey::Enter),
        Stroke::Key(NamedKey::BTab),
        Stroke::Digit(1),
        Stroke::Text("a1"),
        Stroke::Text("\u{ff11}"),
        Stroke::Text("a\u{ff11}"),
        Stroke::Text("\r"),
        Stroke::Paste("a"),
        Stroke::RawPaste("a"),
    ];
    for stroke in answers {
        assert!(OwnStroke::of(stroke).is_none(), "{stroke:?}");
    }
}

#[test]
fn pos_the_table_gives_the_writer_of_an_agent() {
    let rig = Rig::idle();
    let sessions = crate::features::sessions::app::Sessions::new();
    let id = AgentId::from_bytes([0x22; 8]);
    assert!(sessions.writer(&id).is_none());

    let clock: Arc<dyn Clock> = rig.clock.clone();
    sessions.add_terminal(id.clone(), Arc::clone(&rig.terminal), clock);

    let writer = sessions.writer(&id).unwrap();
    assert!(Arc::ptr_eq(writer.terminal(), &rig.terminal));
    assert!(Arc::ptr_eq(&sessions.writer(&id).unwrap(), &writer));
    sessions.drop_terminal(&id);
    assert!(sessions.writer(&id).is_none());
}

#[test]
fn pos_read_until_stops_at_the_reading_that_is_done() {
    let rig = Rig::idle();
    let held = rig.held();
    let looks = std::cell::Cell::new(0);
    let done = |_: &Reading| {
        looks.set(looks.get() + 1);
        looks.get() == 2
    };

    let found = held.read_until(5, Duration::from_millis(1), done).unwrap();

    assert!(found.is_some());
    assert_eq!(looks.get(), 2);
}

#[test]
fn neg_read_until_gives_none_after_its_tries() {
    let rig = Rig::idle();
    let held = rig.held();
    let looks = std::cell::Cell::new(0);
    let done = |_: &Reading| {
        looks.set(looks.get() + 1);
        false
    };

    let found = held.read_until(3, Duration::from_millis(1), done).unwrap();

    assert!(found.is_none());
    assert_eq!(looks.get(), 3);
}

#[test]
fn pos_a_reading_that_shows_vim_teaches_vim_and_a_new_terminal_is_unknown() {
    let rig = Rig::new(Setup {
        vim: fake_claude::machine::Vim::Insert,
        ..Setup::default()
    });
    assert_eq!(rig.writer.editor(), Editor::Unknown);
    let held = rig.held();
    let on = held.read().unwrap();
    assert!(on.vim.is_some());
    assert_eq!(rig.writer.editor(), Editor::Vim);

    // Vim's normal mode draws no marker.
    held.send(on, Stroke::Key(NamedKey::Escape)).unwrap();
    rig.advance(40);
    rig.shows("the marker is gone", |r| r.vim.is_none());
    held.read().unwrap();
    assert_eq!(rig.writer.editor(), Editor::Vim);

    rig.writer.learned(Editor::Plain);
    assert_eq!(rig.writer.editor(), Editor::Plain);
    assert_eq!(Rig::idle().writer.editor(), Editor::Unknown);
}

#[test]
fn neg_debug_of_a_taken_reading_shows_no_text() {
    let rig = Rig::new(Setup {
        draft: "canary".to_owned(),
        ..Setup::default()
    });
    let held = rig.held();
    let shown = format!("{:?}", held.read().unwrap());
    assert!(!shown.contains("canary"), "{shown}");
}
