//! LC-3: what a fresh capture of a real program's screen gives, in words and never in its text.
//! It only tunes `Waits`; the orchestrator runs it, with `NIKA_PROBE_PROGRAM`, `NIKA_PROBE_DIR`
//! and `NIKA_PROBE_WAITS` (`quiet,longest` in milliseconds, for example `30,300`).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::ids::AgentId;
use nika_screen::mode::{Footer, footer};
use nika_screen::screen::Size;
use nika_screen::{Filter, Profile, Term};

use crate::features::sessions::{
    LaunchPlan, OnExit, OsPeerIdentity, PortablePtySpawn, PtySpawn, ScreenModel, Screens, TermSize,
    Terminal, TerminalSink, View, VtScreens, Waits,
};

/// The variables of the probe, in the order they are read.
const VARIABLES: [&str; 3] = ["NIKA_PROBE_PROGRAM", "NIKA_PROBE_DIR", "NIKA_PROBE_WAITS"];

const FOR: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_millis(200);
const SIZES: [(u16, u16); 3] = [(120, 40), (80, 24), (200, 60)];

/// The same bytes the host's screen is drawn from, on a screen of the probe's own.
struct Shadow {
    filter: Filter,
    term: Term,
    last_byte: Instant,
}

/// The host's screen model, with the [`Shadow`] fed beside it.
struct Probed {
    model: Box<dyn ScreenModel>,
    shadow: Arc<Mutex<Shadow>>,
}

impl ScreenModel for Probed {
    fn feed(&mut self, bytes: &[u8]) -> crate::features::sessions::Output {
        let mut shadow = self.shadow.lock().unwrap();
        let filtered = shadow.filter.feed(bytes);
        shadow.term.feed(&filtered);
        shadow.last_byte = Instant::now();
        drop(shadow);
        self.model.feed(bytes)
    }

    fn resize(&mut self, size: TermSize) {
        let shown = Size::new(size.cols(), size.rows()).unwrap();
        self.shadow.lock().unwrap().term.resize(shown);
        self.model.resize(size);
    }

    fn facts(&self) -> crate::features::sessions::ScreenFacts {
        self.model.facts()
    }

    fn repaint(&self, view: View) -> Vec<u8> {
        self.model.repaint(view)
    }

    fn in_frame(&self) -> bool {
        self.model.in_frame()
    }
}

/// The five words of one capture, as `shadow` shows the screen right after it.
fn words(shadow: &Shadow, quiet: Duration) -> [&'static str; 5] {
    let screen = shadow.term.screen();
    let mut again = Term::new(shadow.term.size());
    again.feed(
        &shadow
            .term
            .repaint(Profile::Attach, shadow.filter.focus_reports()),
    );
    let word = |yes: bool, then: &'static str, or: &'static str| if yes { then } else { or };
    [
        word(shadow.last_byte.elapsed() >= quiet, "quiet", "limit"),
        word(shadow.filter.in_frame(), "frame open", "frame closed"),
        word(
            footer(&screen) == Footer::Unknown,
            "footer unknown",
            "footer known",
        ),
        word(again.screen() == screen, "repaint equal", "repaint differs"),
        word(
            shadow.term.bracketed_paste(),
            "paste mode on",
            "paste mode off",
        ),
    ]
}

/// The value of each of [`VARIABLES`]; fails with the name of the first that is missing.
fn variables() -> [String; 3] {
    VARIABLES.map(|name| std::env::var(name).unwrap_or_else(|_| panic!("the probe needs {name}")))
}

fn waits(text: &str) -> Waits {
    let (quiet, longest) = text
        .split_once(',')
        .expect("NIKA_PROBE_WAITS: quiet,longest");
    let millis = |part: &str| Duration::from_millis(part.parse().expect("milliseconds"));
    Waits {
        quiet: millis(quiet),
        quiet_max: millis(longest),
        ..Waits::default()
    }
}

#[test]
#[ignore = "LC-3: the orchestrator runs it with a real program"]
fn probe_lc3_fresh_captures() {
    let [program, folder, wanted] = variables();
    let waits = waits(&wanted);
    let shadow = Arc::new(Mutex::new(Shadow {
        filter: Filter::new(Profile::Attach),
        term: Term::new(Size::DEFAULT),
        last_byte: Instant::now(),
    }));
    let model = Probed {
        model: VtScreens.open(),
        shadow: Arc::clone(&shadow),
    };
    let id = AgentId::from_bytes([0x33; 8]);
    let terminal = Terminal::start(&id, Box::new(model), waits).unwrap();
    let plan = LaunchPlan {
        program: PathBuf::from(program),
        args: Vec::new(),
        env: std::env::vars_os().collect(),
        cwd: PathBuf::from(folder),
    };
    let exited = Arc::new(AtomicBool::new(false));
    let told = Arc::clone(&exited);
    let on_exit: OnExit = Box::new(move |_| told.store(true, Ordering::SeqCst));
    let sink = Arc::clone(&terminal) as Arc<dyn TerminalSink>;
    let pty = PortablePtySpawn::new(&OsPeerIdentity::default());
    let spawned = pty
        .spawn(&plan, id, sink, on_exit)
        .expect("the program did not start");
    // Ends the program however the probe leaves.
    let running = EndsTheProgram {
        pid: spawned.pid,
        exited,
    };

    let counts = captures(&terminal, &shadow, waits.quiet, &running.exited);
    for (word, count) in counts {
        println!("{word}: {count}");
    }
}

/// Captures at each of [`SIZES`] in turn for [`FOR`], or until the program or its screen is gone.
/// Gives how often each word came.
fn captures(
    terminal: &Terminal,
    shadow: &Mutex<Shadow>,
    quiet: Duration,
    exited: &AtomicBool,
) -> BTreeMap<&'static str, u32> {
    let mut counts = BTreeMap::new();
    let begun = Instant::now();
    for (capture, &(cols, rows)) in (0_u32..).zip(SIZES.iter().cycle()) {
        if begun.elapsed() >= FOR {
            break;
        }
        terminal.set_size(TermSize::new(cols, rows).unwrap());
        thread::sleep(EVERY);
        if exited.load(Ordering::SeqCst) {
            println!("{capture} {cols}x{rows}: program ended");
            break;
        }
        if terminal.fresh_facts().is_err() {
            println!("{capture} {cols}x{rows}: screen unavailable");
            break;
        }
        let words = words(&shadow.lock().unwrap(), quiet);
        println!("{capture} {cols}x{rows}: {}", words.join(", "));
        for word in words {
            *counts.entry(word).or_default() += 1;
        }
    }
    counts
}

/// Ends the program the probe started, by the pid it holds, also when the probe fails. One that
/// has ended is left alone.
struct EndsTheProgram {
    pid: u32,
    exited: Arc<AtomicBool>,
}

impl Drop for EndsTheProgram {
    fn drop(&mut self) {
        if self.exited.load(Ordering::SeqCst) {
            return;
        }
        let pid = self.pid.to_string();
        let mut end = if cfg!(windows) {
            let mut end = Command::new("taskkill");
            end.args(["/PID", &pid, "/T", "/F"]);
            end
        } else {
            let mut end = Command::new("kill");
            end.args(["-KILL", &pid]);
            end
        };
        let ended = end.status();
        println!(
            "the program was ended: {}",
            ended.is_ok_and(|s| s.success())
        );
    }
}
