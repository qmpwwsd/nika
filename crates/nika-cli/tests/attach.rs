//! The E4 demo: `nika attach` runs in a terminal the test makes, against a host of the test's own
//! sandbox and the scripted stand-in for claude. The terminal of whoever runs the tests is never
//! used.
//!
//! What the terminal shows is read with a terminal model. The raw bytes are looked at on Unix
//! only: on Windows `ConPTY` draws its own stream from what the program wrote.
//!
//! One file over 400 lines: the test's terminal and the tests that read it change together.

#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
mod common;
#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
#[path = "common/project.rs"]
mod project;

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use common::{DEADLINE, HostProcess, Sandbox, TestResult, wait_until};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{AgentStatus, ClientKind, HelloArgs, PROTO};
use nika_kernel::view::Snapshot;
use nika_platform::procinfo::own_exe_realpath;
use nika_platform::pty::{PtyChild, PtyCommand, PtyResizer, PtySize, spawn_pty};
use nika_screen::Term;
use nika_screen::screen::Size;
use project::{project, rows, spawn, spawned_id};
use serde_json::{from_value, json};

/// Far above any wait here, so the host does not idle out during a test.
const NEVER_IDLE_MS: u64 = 60_000;

/// The longest a test waits for a terminal to show something: it covers the start of `nika`.
const SHOWN_WITHIN: Duration = Duration::from_secs(10);

/// The footer of the fake's screen, drawn last.
const FOOTER: &str = "accept edits on";

/// The size of the first terminal, and of a second one.
const WIDE: PtySize = PtySize {
    rows: 30,
    cols: 100,
};
const NARROW: PtySize = PtySize { rows: 24, cols: 80 };

/// `Ctrl-]`.
const DETACH: &str = "\x1d";

/// What `nika attach` writes to put a terminal back (`cmd/attach/pump.rs`).
#[cfg(unix)]
const RESTORE: &str = "\x1b[r\x1b(B\x1b)B\x1b[0m\x1b[0 q\x1b[?1l\x1b>\x1b[?1000l\
                       \x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1005l\x1b[?1006l\
                       \x1b[?2004l\x1b[?2026l\x1b[?25h\x1b[?1049l";

/// How a repaint of the host starts.
#[cfg(unix)]
const REPAINT: &str = "\x1b[?2026l\x1b[?1000l";

/// Whether `bytes` hold `text`.
fn holds(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

/// The rows a terminal of `size` shows after `bytes`.
fn picture(bytes: &[u8], size: PtySize) -> TestResult<Vec<String>> {
    let size = Size::new(size.cols, size.rows).ok_or("no size of a screen")?;
    let mut term = Term::new(size);
    term.feed(bytes);
    Ok(term.screen().texts())
}

/// A host with one project.
struct World {
    // Dropped in this order: the host ends before its folder is removed.
    host: HostProcess,
    sandbox: Sandbox,
    folder: PathBuf,
}

impl World {
    fn new() -> TestResult<Self> {
        let sandbox = Sandbox::new()?;
        let (folder, key) = project(&sandbox, "project")?;
        // This test binary stands in for the app: only the app is shown the list of sessions.
        let config = json!({
            "idle_ms": NEVER_IDLE_MS,
            "projects": [[key, folder]],
            "app_exe": own_exe_realpath()?,
        });
        let mut host = sandbox.host(&config.to_string())?;
        sandbox.wait_for(&mut host)?;
        Ok(Self {
            host,
            sandbox,
            folder,
        })
    }

    /// Starts the agent `name` with `brief`.
    fn agent(&self, name: &str, brief: &str) -> TestResult {
        spawned_id(&spawn(&self.sandbox, &self.folder, name, brief)?, name)?;
        Ok(())
    }

    /// `nika attach <name>` in a new terminal of `size`.
    fn attach(&self, name: &str, size: PtySize) -> TestResult<Terminal> {
        Terminal::start(&self.sandbox.nika(&["attach", name]), &self.folder, size)
    }

    /// How many terminals the host tells the app are attached to the agent `name`.
    fn terminals(&self, name: &str) -> TestResult<Option<u32>> {
        let mut client = self.sandbox.record()?.ok_or("no host.json")?.connect()?;
        client.hello(&HelloArgs {
            proto: PROTO,
            client: ClientKind::App,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            agent_token: None,
        })?;
        let snapshot: Snapshot = from_value(client.call(OpName::SnapshotGet, json!({}))?)?;
        let mut rows = snapshot.groups.iter().flat_map(|group| &group.sessions);
        Ok(rows
            .find(|row| row.agent.as_ref().is_some_and(|a| a.name.as_str() == name))
            .map(|row| row.terminals))
    }
}

/// A program in a terminal of the test's own, and all it has written there. Drop ends it.
struct Terminal {
    /// `None` only while [`Terminal::exit_code`] waits for it, or after that wait gave up.
    child: Option<PtyChild>,
    ended: bool,
    size: PtySize,
    writer: Box<dyn Write + Send>,
    resizer: PtyResizer,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Terminal {
    fn start(command: &Command, folder: &Path, size: PtySize) -> TestResult<Self> {
        let mut env: Vec<(OsString, OsString)> = command
            .get_envs()
            .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
            .collect();
        if cfg!(unix) {
            env.push(("SHELL".into(), "/bin/sh".into()));
        }
        let command = PtyCommand {
            program: command.get_program().into(),
            args: command.get_args().map(ToOwned::to_owned).collect(),
            env,
            cwd: folder.to_path_buf(),
        };
        let mut child = spawn_pty(&command, size)?;
        let writer = child.take_writer();
        let resizer = child.resizer();
        let mut reader = child.take_reader();
        let written = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&written);
        // It ends when the child is dropped.
        thread::spawn(move || {
            let mut buf = [0; 4096];
            while let Ok(read @ 1..) = reader.read(&mut buf) {
                let mut all = into.lock().unwrap_or_else(PoisonError::into_inner);
                all.extend_from_slice(&buf[..read]);
            }
        });
        Ok(Self {
            child: Some(child),
            ended: false,
            size,
            writer,
            resizer,
            written,
        })
    }

    /// What was written so far, from the byte `from` on.
    fn since(&self, from: usize) -> Vec<u8> {
        let all = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(from..).unwrap_or_default().to_vec()
    }

    /// The bytes written so far: a mark for [`Terminal::since`].
    fn mark(&self) -> usize {
        self.since(0).len()
    }

    fn type_text(&mut self, text: &str) -> TestResult {
        self.writer.write_all(text.as_bytes())?;
        self.writer.flush()?;
        Ok(())
    }

    fn resize(&mut self, size: PtySize) -> TestResult {
        self.resizer.resize(size)?;
        self.size = size;
        Ok(())
    }

    /// Waits until `ready` says so about what was written from `from` on. `what` names it.
    fn wait(
        &self,
        what: &str,
        from: usize,
        mut ready: impl FnMut(&[u8]) -> TestResult<bool>,
    ) -> TestResult {
        wait_until(SHOWN_WITHIN, || ready(&self.since(from))).map_err(|e| {
            let written = self.since(0);
            let tail = &written[written.len().saturating_sub(3000)..];
            format!(
                "waited for {what}: {e}; the terminal got \"{}\"",
                String::from_utf8_lossy(tail).escape_debug()
            )
            .into()
        })
    }

    /// Waits until a terminal of `size` that got what was written from `from` on shows every one
    /// of `texts`.
    fn wait_picture(&self, from: usize, size: PtySize, texts: &[&str]) -> TestResult {
        self.wait(&format!("{texts:?} on the screen"), from, |bytes| {
            let shown = picture(bytes, size)?.join("\n");
            Ok(texts.iter().all(|text| shown.contains(text)))
        })
    }

    /// [`Terminal::wait_picture`] over all that was written, at this terminal's size.
    fn shows(&self, texts: &[&str]) -> TestResult {
        self.wait_picture(0, self.size, texts)
    }

    /// Presses Enter until the screen shows `text`: a new size may not be in force yet when the
    /// first Enter arrives.
    fn enter_until(&mut self, text: &str) -> TestResult {
        let size = self.size;
        let written = Arc::clone(&self.written);
        let writer = &mut self.writer;
        wait_until(SHOWN_WITHIN, || {
            writer.write_all(b"\r")?;
            writer.flush()?;
            // A short wait for the answer to this Enter; then the next one.
            let answered = wait_until(Duration::from_millis(300), || {
                let all = written.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(picture(&all, size)?.join("\n").contains(text))
            });
            Ok(answered.is_ok())
        })
        .map_err(|e| format!("waited for {text:?} after Enter: {e}").into())
    }

    /// Waits for the line `line` that `nika attach` ends with, then for the end, and gives the
    /// exit code.
    fn ends_with(&mut self, line: &str) -> TestResult<Option<i32>> {
        self.shows(&[line])?;
        let code = self.exit_code()?;
        if cfg!(unix) {
            let written = self.since(0);
            let text = String::from_utf8_lossy(&written);
            assert!(text.trim_end().ends_with(line), "{}", text.escape_debug());
        }
        Ok(code)
    }

    /// Waits for the program to end.
    fn exit_code(&mut self) -> TestResult<Option<i32>> {
        let mut child = self.child.take().ok_or("waited for twice")?;
        let pid = child.pid();
        let (tx, ended) = mpsc::channel();
        thread::spawn(move || {
            let code = child.wait();
            // The child goes back, so that what is not read yet stays readable.
            let _ = tx.send((child, code));
        });
        let Ok((child, code)) = ended.recv_timeout(DEADLINE) else {
            force_end(pid);
            return Err(format!("nika attach still runs after {DEADLINE:?}").into());
        };
        self.child = Some(child);
        self.ended = true;
        Ok(code?)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut()
            && !self.ended
        {
            // Best effort: it may have ended by itself. The reader still runs, as the wait needs.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Ends the process `pid`, a child of this test that is not waited for yet.
fn force_end(pid: u32) {
    let pid = pid.to_string();
    let (program, args): (&str, [&str; 2]) = if cfg!(windows) {
        ("taskkill", ["/F", "/PID"])
    } else {
        ("kill", ["-s", "KILL"])
    };
    let _ = Command::new(program).args(args).arg(pid).status();
}

/// The unix bytes that put the terminal back are all there, in one piece.
fn assert_restored(terminal: &Terminal) {
    #[cfg(unix)]
    assert!(
        holds(&terminal.since(0), RESTORE),
        "no RESTORE in the output"
    );
    #[cfg(windows)]
    let _ = terminal;
}

#[test]
fn pos_attach_type_resize_detach_and_attach_again() -> TestResult {
    let world = World::new()?;
    world.agent("demo", "fake tui now")?;
    let mut terminal = world.attach("demo", WIDE)?;

    terminal.shows(&[FOOTER])?;
    terminal.type_text("hello\r")?;
    terminal.shows(&["you typed: hello", FOOTER])?;

    // The agent draws nothing by itself after a new size: what comes now is the host's repaint.
    let before = terminal.mark();
    terminal.resize(NARROW)?;
    terminal.wait_picture(before, NARROW, &["you typed: hello", FOOTER])?;
    #[cfg(unix)]
    terminal.wait("a repaint", before, |bytes| Ok(holds(bytes, REPAINT)))?;
    let listed = rows(&world.sandbox)?;
    assert!(
        listed.iter().any(|row| row.name.as_str() == "demo"
            && matches!(row.status, AgentStatus::Working | AgentStatus::Waiting)),
        "{listed:?}"
    );

    terminal.type_text(DETACH)?;
    assert_eq!(terminal.ends_with("detached from demo")?, Some(0));
    assert_restored(&terminal);

    let again = world.attach("demo", WIDE)?;
    again.shows(&["you typed: hello", FOOTER])
}

#[test]
fn pos_two_terminals_share_an_agent_and_the_newest_typist_sets_the_size() -> TestResult {
    // Only Unix has `stty`: elsewhere the agent says `unknown`, and the sizes are not proven.
    let (narrow, wide) = if cfg!(unix) {
        ("size 24 80", "size 30 100")
    } else {
        ("size unknown", "size unknown")
    };
    let world = World::new()?;
    world.agent("demo", "fake stty-size now")?;
    let mut first = world.attach("demo", WIDE)?;
    first.shows(&["ready"])?;
    let mut second = world.attach("demo", NARROW)?;
    second.shows(&["ready"])?;
    second.enter_until(narrow)?;

    let before = second.mark();
    first.enter_until(wide)?;

    // The other terminal gets the screen of the new size, though its own stays 80 by 24.
    second.wait_picture(before, WIDE, &[wide])?;
    #[cfg(unix)]
    second.wait("a repaint", before, |bytes| Ok(holds(bytes, REPAINT)))?;
    Ok(())
}

#[test]
fn neg_s9_nothing_dropped_reaches_the_users_terminal() -> TestResult {
    let world = World::new()?;
    world.agent("demo", "fake escapes now")?;
    let mut terminal = world.attach("demo", WIDE)?;
    terminal.shows(&["beforeafter", FOOTER])?;
    // The agent draws the sequences again, so they also pass the live filter.
    terminal.type_text("x\r")?;
    terminal.shows(&["you typed: x", "beforeafter", FOOTER])?;
    terminal.type_text(DETACH)?;
    assert_eq!(terminal.ends_with("detached from demo")?, Some(0));

    let written = terminal.since(0);
    let mut dropped = vec![
        "\x1b]52;",
        "\x1b]1337;",
        "\x1bP",
        "\x1b_",
        "\x1b^",
        "\x1bX",
        "\x1b[>c",
        "\x1b[21t",
        "\x1b[?2026$p",
        "\x1b[>q",
        "\x1b[?u",
    ];
    // ConPTY asks these two of its own terminal.
    if cfg!(unix) {
        dropped.extend(["\x1b[c", "\x1b[6n"]);
    }
    for sequence in dropped {
        assert!(!holds(&written, sequence), "{sequence:?} came through");
    }
    Ok(())
}

#[test]
fn neg_attach_inside_an_agent_is_refused() -> TestResult {
    let world = World::new()?;
    // `inner` attaches to itself: an agent sees only its own row, so only then is the host asked.
    world.agent("inner", "fake nika-attach now")?;
    let terminal = world.attach("inner", WIDE)?;

    terminal.shows(&["the host refused"])?;

    // The test's own terminal, and not the agent's attempt.
    wait_until(DEADLINE, || Ok(world.terminals("inner")? == Some(1)))?;
    Ok(())
}

#[test]
fn pos_the_host_going_away_ends_attach() -> TestResult {
    let world = World::new()?;
    world.agent("demo", "fake tui now")?;
    let mut terminal = world.attach("demo", WIDE)?;
    terminal.shows(&[FOOTER])?;

    let World { host, sandbox, .. } = world;
    drop(host);

    let line = "the connection to the nika host is gone";
    assert_eq!(terminal.ends_with(line)?, Some(1));
    assert_restored(&terminal);
    drop(sandbox);
    Ok(())
}
