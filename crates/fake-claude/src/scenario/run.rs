//! Playing a script: the clock it waits on and the ways out of the process.

use std::io::{self, BufRead};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{End, Plan, Step};
use crate::args::Args;
use crate::hooks::{Hooks, run_program};
use crate::out::Out;

/// How the script waits for the time of its next hook.
pub(crate) trait Clock {
    /// Returns when `ms` milliseconds have passed since the start; at once when they have.
    fn wait_until(&mut self, ms: u64);
}

/// The clock of the process: sleeps.
pub(crate) struct RealClock {
    start: Instant,
}

impl RealClock {
    /// A clock whose start is now.
    pub(crate) fn start() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Clock for RealClock {
    fn wait_until(&mut self, ms: u64) {
        let due = self.start + Duration::from_millis(ms);
        if let Some(left) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(left);
        }
    }
}

/// A script being played: the argv, the folder and the four ways out of the process.
pub(crate) struct Run<'a> {
    pub(crate) args: &'a Args,
    /// The working folder, for the `cwd` field.
    pub(crate) cwd: &'a str,
    pub(crate) hooks: &'a mut dyn Hooks,
    pub(crate) clock: &'a mut dyn Clock,
    /// Where `/exit` comes from.
    pub(crate) input: &'a mut dyn BufRead,
    pub(crate) out: &'a mut dyn Out,
}

impl Run<'_> {
    /// Plays `plan` and returns the exit code. An error is a line that the record did not take.
    pub(crate) fn play(&mut self, plan: &Plan) -> io::Result<u8> {
        if plan.prints_brief {
            self.out.line(&crate::brief_line(&self.args.brief))?;
        }
        self.post_all(&plan.steps)?;
        match plan.end {
            End::Tui(tui) => {
                self.tui(tui)?;
                Ok(0)
            }
            End::Exit(code) => Ok(code),
            End::ExitAfter(ms) => {
                self.clock.wait_until(ms);
                Ok(0)
            }
            End::Wait => {
                self.wait_for_exit()?;
                Ok(0)
            }
            End::AsksStatus => {
                self.out.line(&nika_status())?;
                self.wait_for_exit()?;
                Ok(0)
            }
            End::AsksAttach => {
                attach_here()?;
                self.wait_for_exit()?;
                Ok(0)
            }
            End::SaysSize => {
                self.say_sizes()?;
                Ok(0)
            }
        }
    }

    /// Plays [`End::SaysSize`].
    fn say_sizes(&mut self) -> io::Result<()> {
        self.out.draw(b"ready\r\n");
        while let Some(line) = self.input_line() {
            if line == "/exit" {
                let fields = json!({"reason": "prompt_input_exit"});
                self.post("SessionEnd", &fields)?;
                break;
            }
            self.out.draw(format!("{}\r\n", stty_size()).as_bytes());
        }
        Ok(())
    }

    /// Posts `steps`, each at its time.
    pub(crate) fn post_all(&mut self, steps: &[Step]) -> io::Result<()> {
        for step in steps {
            self.clock.wait_until(step.at_ms);
            let reply = self.post(step.event, &step.fields)?;
            if step.event == "PermissionRequest" {
                // The hook returned only when the host answered, or the hook failed.
                self.out
                    .line(&format!("permission-reply {}", shown(reply.as_ref())))?;
            }
        }
        Ok(())
    }

    /// The next line of the input without its ends, `None` at the end of the input or on a read
    /// error. A line that is not UTF-8 is read as text with its bad bytes replaced.
    pub(crate) fn input_line(&mut self) -> Option<String> {
        let mut line = Vec::new();
        if matches!(self.input.read_until(b'\n', &mut line), Ok(0) | Err(_)) {
            return None;
        }
        Some(String::from_utf8_lossy(&line).trim().to_owned())
    }

    /// Posts one hook and records it with its reply.
    pub(crate) fn post(&mut self, event: &str, fields: &Value) -> io::Result<Option<Value>> {
        let body = self.body(event, fields);
        let reply = self.hooks.post(event, &body);
        self.out
            .line(&format!("posted {event} {}", shown(reply.as_ref())))?;
        Ok(reply)
    }

    /// The body of a hook: the event's fields and the three that every event has.
    fn body(&self, event: &str, fields: &Value) -> Value {
        let mut body = fields.as_object().cloned().unwrap_or_default();
        body.insert("session_id".to_owned(), self.args.session_id.clone().into());
        body.insert("hook_event_name".to_owned(), event.into());
        body.insert("cwd".to_owned(), self.cwd.into());
        Value::Object(body)
    }

    /// Reads input lines until `/exit`, which ends the session, or the end of the input, which
    /// ends the program with no `SessionEnd`. A read error is the end of the input, and a line that
    /// is not UTF-8 is read as text with its bad bytes replaced.
    fn wait_for_exit(&mut self) -> io::Result<()> {
        while let Some(line) = self.input_line() {
            if line == "/exit" {
                let fields = json!({"reason": "prompt_input_exit"});
                self.post("SessionEnd", &fields)?;
                break;
            }
        }
        Ok(())
    }
}

/// How long `nika status` may take: past its own wait for the host's answer.
const STATUS_TIMEOUT: Duration = Duration::from_secs(10);

/// `nika-status` and what the `nika` beside this program printed for `status`, as one JSON text;
/// `nika-status failed` when it could not be run or did not exit with 0.
fn nika_status() -> String {
    let said = std::env::current_exe().ok().and_then(|own| {
        let nika = own.with_file_name(format!("nika{}", std::env::consts::EXE_SUFFIX));
        run_program(nika.to_str()?, &["status"], "", STATUS_TIMEOUT)
    });
    let said = said.map_or_else(|| "failed".to_owned(), |text| Value::from(text).to_string());
    format!("nika-status {said}")
}

/// How long `nika attach` may run here. A host that refuses it answers long before.
const ATTACH_TIMEOUT: Duration = Duration::from_secs(10);

/// Runs `nika attach inner` of the `nika` beside this program, with this program's own standard
/// input, output and error, and ends it when it takes longer than [`ATTACH_TIMEOUT`].
fn attach_here() -> io::Result<()> {
    let nika =
        std::env::current_exe()?.with_file_name(format!("nika{}", std::env::consts::EXE_SUFFIX));
    let mut child = Command::new(nika).args(["attach", "inner"]).spawn()?;
    let start = Instant::now();
    while child.try_wait()?.is_none() {
        if start.elapsed() > ATTACH_TIMEOUT {
            child.kill()?;
            child.wait()?;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// `size <rows> <cols>` as `stty size` says it of standard input, or `size unknown` where it
/// cannot say (Windows has no `stty`).
fn stty_size() -> String {
    let said = Command::new("/bin/stty")
        .arg("size")
        .stdin(Stdio::inherit())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok());
    format!("size {}", said.as_deref().map_or("unknown", str::trim))
}

/// A reply as one line of compact JSON, `(empty)` for a command hook that printed nothing
/// (`Value::Null`), or `failed` for a hook that failed.
fn shown(reply: Option<&Value>) -> String {
    match reply {
        None => "failed".to_owned(),
        Some(Value::Null) => "(empty)".to_owned(),
        Some(reply) => reply.to_string(),
    }
}
