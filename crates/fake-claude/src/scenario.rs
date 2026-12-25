//! The scripts: which hooks each brief plays, and when, then what fake-claude does next.

use std::io::{self, BufRead};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::args::Args;
use crate::hooks::{Hooks, run_program};
use crate::out::Out;
use crate::tui::Tui;

/// One hook of a script.
#[derive(Debug)]
pub(crate) struct Step {
    /// When the hook is posted, in milliseconds from the start.
    pub(crate) at_ms: u64,
    /// The hook's event name.
    pub(crate) event: &'static str,
    /// The event's fields, which join `session_id`, `hook_event_name` and `cwd` in the body.
    pub(crate) fields: Value,
}

/// What fake-claude does after the last hook.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// Read input lines: `/exit` posts `SessionEnd` and exits 0, the end of input exits 0.
    Wait,
    /// Exit with this code at once, with no `SessionEnd`.
    Exit(u8),
    /// Stay alive, reading nothing, until this many milliseconds from the start have passed, then
    /// exit 0 with no `SessionEnd`: an agent that runs for a while and ends by itself.
    ExitAfter(u64),
    /// Run the `nika` beside this program with `status`, write what it printed as one line, then
    /// wait as [`End::Wait`] does: a command inside an agent's tree, with that agent's environment.
    AsksStatus,
    /// Run the `nika` beside this program with `attach inner`, on this program's own terminal, then
    /// wait as [`End::Wait`] does: an attach from inside an agent's tree. The agent that gets this
    /// brief is named `inner`: the host shows an agent only its own row, so only an attach to
    /// itself reaches the host's `session.attach`.
    AsksAttach,
    /// Say `ready`, then after each line of input the size `stty` gives for the terminal
    /// (`size <rows> <cols>`, or `size unknown`), until `/exit` or the end of the input.
    SaysSize,
    /// Draw a full screen and read lines until `/exit`.
    Tui(Tui),
}

/// A script.
#[derive(Debug)]
pub(crate) struct Plan {
    pub(crate) steps: Vec<Step>,
    pub(crate) end: End,
    /// Whether the brief's length and SHA-256 are printed first.
    pub(crate) prints_brief: bool,
}

/// The script for the exact text of `brief`.
pub(crate) fn plan(brief: &str) -> Plan {
    let waits = |steps| Plan {
        steps,
        end: End::Wait,
        prints_brief: false,
    };
    if let Some(ms) = exit_after_ms(brief) {
        return Plan {
            steps: vec![prompt(brief)],
            end: End::ExitAfter(ms),
            prints_brief: false,
        };
    }
    let screen = |tui| Plan {
        steps: Vec::new(),
        end: End::Tui(tui),
        prints_brief: false,
    };
    match brief {
        "fake tui now" => screen(Tui::Plain),
        "fake escapes now" => screen(Tui::Escapes),
        "fake trust-first now" => screen(Tui::TrustFirst),
        "fake nika-attach now" => Plan {
            steps: vec![prompt(brief)],
            end: End::AsksAttach,
            prints_brief: false,
        },
        "fake stty-size now" => Plan {
            steps: vec![prompt(brief)],
            end: End::SaysSize,
            prints_brief: false,
        },
        "say hello" => waits(hello(brief, "echo hello")),
        "fake canary-secret now" => waits(hello(brief, &crate::canary())),
        "fake background-task now" => waits(vec![prompt(brief), stop(json!([{"id": "b1"}]))]),
        "fake hold-permission now" => waits(vec![
            prompt(brief),
            step(TOOL_MS, "PermissionRequest", tool("echo hello")),
            stop(json!([])),
        ]),
        "fake nika-status now" => Plan {
            steps: vec![prompt(brief)],
            end: End::AsksStatus,
            prints_brief: false,
        },
        "fake exit-nonzero now" => Plan {
            steps: vec![prompt(brief)],
            end: End::Exit(3),
            prints_brief: false,
        },
        _ => Plan {
            steps: vec![prompt(brief), stop(json!([]))],
            end: End::Wait,
            prints_brief: true,
        },
    }
}

/// The longest an agent of `fake exit-after <n> ms` stays: a test that names more is a mistake,
/// and the brief then falls to the script of any other text.
const MAX_EXIT_AFTER_MS: u64 = 60_000;

/// The `<n>` of the brief `fake exit-after <n> ms`, `<n>` being plain digits (at most 5, so no
/// sign, point, underscore or overflow) of at most [`MAX_EXIT_AFTER_MS`]; `None` for any other text.
fn exit_after_ms(brief: &str) -> Option<u64> {
    let digits = brief
        .strip_prefix("fake exit-after ")?
        .strip_suffix(" ms")?;
    if digits.is_empty() || digits.len() > 5 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|ms| *ms <= MAX_EXIT_AFTER_MS)
}

/// When the tool is announced, in milliseconds from the start.
const TOOL_MS: u64 = 300;

/// When the tool's result is posted.
const RESULT_MS: u64 = 350;

/// When the turn ends.
const STOP_MS: u64 = 1000;

fn step(at_ms: u64, event: &'static str, fields: Value) -> Step {
    Step {
        at_ms,
        event,
        fields,
    }
}

fn prompt(brief: &str) -> Step {
    step(0, "UserPromptSubmit", json!({"prompt": brief}))
}

/// A Bash tool call of `command`.
fn tool(command: &str) -> Value {
    json!({"tool_name": "Bash", "tool_input": {"command": command}})
}

fn stop(background_tasks: Value) -> Step {
    let mut fields = json!({"stop_hook_active": false});
    fields["background_tasks"] = background_tasks;
    step(STOP_MS, "Stop", fields)
}

/// The turn of `say hello`: the prompt, a Bash call of `command`, its result, the end.
fn hello(brief: &str, command: &str) -> Vec<Step> {
    let mut result = tool("echo hello");
    result["tool_response"] = json!({"stdout": "hello\n", "stderr": "", "interrupted": false});
    vec![
        prompt(brief),
        step(TOOL_MS, "PreToolUse", tool(command)),
        step(RESULT_MS, "PostToolUse", result),
        stop(json!([])),
    ]
}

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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{End, plan};

    /// The events and times of a script.
    fn shape(brief: &str) -> Vec<(u64, &'static str)> {
        plan(brief)
            .steps
            .iter()
            .map(|s| (s.at_ms, s.event))
            .collect()
    }

    #[test]
    fn pos_say_hello_is_four_events_at_0_300_350_and_1000_ms() {
        let plan = plan("say hello");
        let steps: Vec<_> = plan.steps.iter().map(|s| (s.at_ms, s.event)).collect();
        assert_eq!(
            steps,
            [
                (0, "UserPromptSubmit"),
                (300, "PreToolUse"),
                (350, "PostToolUse"),
                (1000, "Stop")
            ]
        );
        assert_eq!(plan.end, End::Wait);
        assert!(!plan.prints_brief);
        assert_eq!(plan.steps[0].fields, json!({"prompt": "say hello"}));
        assert_eq!(
            plan.steps[1].fields,
            json!({"tool_name": "Bash", "tool_input": {"command": "echo hello"}})
        );
        assert_eq!(
            plan.steps[2].fields["tool_input"],
            json!({"command": "echo hello"})
        );
        assert_eq!(plan.steps[3].fields["background_tasks"], json!([]));
    }

    #[test]
    fn pos_background_task_stops_with_one_background_task() {
        let plan = plan("fake background-task now");
        let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
        assert_eq!(events, ["UserPromptSubmit", "Stop"]);
        assert_eq!(
            plan.steps[1].fields["background_tasks"],
            json!([{"id": "b1"}])
        );
        assert_eq!(plan.end, End::Wait);
    }

    #[test]
    fn pos_hold_permission_asks_between_the_prompt_and_the_stop() {
        let plan = plan("fake hold-permission now");
        let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
        assert_eq!(events, ["UserPromptSubmit", "PermissionRequest", "Stop"]);
        assert_eq!(plan.steps[1].fields["tool_name"], "Bash");
        assert_eq!(plan.end, End::Wait);
    }

    #[test]
    fn pos_nika_status_posts_the_prompt_and_then_asks() {
        let plan = plan("fake nika-status now");
        let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
        assert_eq!(events, ["UserPromptSubmit"]);
        assert_eq!(plan.end, End::AsksStatus);
    }

    #[test]
    fn pos_nika_attach_posts_the_prompt_and_then_attaches_to_itself() {
        let plan = plan("fake nika-attach now");
        let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
        assert_eq!(events, ["UserPromptSubmit"]);
        assert_eq!(plan.end, End::AsksAttach);
    }

    #[test]
    fn pos_stty_size_posts_the_prompt_and_then_says_sizes() {
        let plan = plan("fake stty-size now");
        let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
        assert_eq!(events, ["UserPromptSubmit"]);
        assert_eq!(plan.end, End::SaysSize);
    }

    #[test]
    fn pos_exit_nonzero_posts_the_prompt_and_exits_3_with_no_session_end() {
        let plan = plan("fake exit-nonzero now");
        let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
        assert_eq!(events, ["UserPromptSubmit"]);
        assert_eq!(plan.end, End::Exit(3));
    }

    #[test]
    fn pos_exit_after_posts_the_prompt_and_exits_at_the_time_the_brief_gives() {
        for (brief, ms) in [
            ("fake exit-after 0 ms", 0),
            ("fake exit-after 1500 ms", 1500),
            ("fake exit-after 60000 ms", 60_000),
        ] {
            let plan = plan(brief);
            let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
            assert_eq!(events, ["UserPromptSubmit"], "{brief}");
            assert_eq!(plan.end, End::ExitAfter(ms), "{brief}");
            assert!(!plan.prints_brief, "{brief}");
        }
    }

    #[test]
    fn neg_exit_after_with_a_time_that_is_not_plain_digits_in_range_is_no_scenario() {
        for near in [
            "fake exit-after 60001 ms",
            "fake exit-after 999999999999999999999 ms",
            "fake exit-after -5 ms",
            "fake exit-after +5 ms",
            "fake exit-after 1_0 ms",
            "fake exit-after 0x10 ms",
            "fake exit-after 1.5 ms",
            "fake exit-after  1500 ms",
            "fake exit-after 1500  ms",
            "fake exit-after 1500ms",
            "fake exit-after 1500 s",
            "fake exit-after  ms",
            "fake exit-after ms",
            "fake exit-after 1500 ms ",
            "Fake exit-after 1500 ms",
        ] {
            let plan = plan(near);
            assert!(plan.prints_brief, "{near:?}");
            assert_eq!(plan.end, End::Wait, "{near:?}");
        }
    }

    #[test]
    fn pos_canary_secret_is_say_hello_with_the_canary_as_the_tool_command() {
        let canary = crate::canary();
        let plan = plan("fake canary-secret now");
        let hello: Vec<_> = plan.steps.iter().map(|s| (s.at_ms, s.event)).collect();
        assert_eq!(hello, shape("say hello"));
        assert_eq!(
            plan.steps[1].fields["tool_input"]["command"],
            canary.as_str()
        );
        // Only the PreToolUse command holds it.
        assert!(!plan.steps[2].fields.to_string().contains(&canary));
        assert_eq!(plan.end, End::Wait);
    }

    #[test]
    fn pos_any_other_brief_is_prompt_and_stop_and_prints_the_brief() {
        for brief in [
            "hello",
            "-x \"q\"\nline é",
            "fake unknown now",
            "say hello now",
        ] {
            let plan = plan(brief);
            let events: Vec<_> = plan.steps.iter().map(|s| s.event).collect();
            assert_eq!(events, ["UserPromptSubmit", "Stop"], "{brief}");
            assert!(plan.prints_brief, "{brief}");
            assert_eq!(plan.end, End::Wait);
            assert_eq!(plan.steps[0].fields, json!({"prompt": brief}));
        }
    }

    #[test]
    fn neg_the_scenario_is_chosen_by_the_exact_text() {
        for near in [
            "say hello ",
            " say hello",
            "Say hello",
            "say  hello",
            "say hello\n",
            "fake background-task",
            "fake background-task now ",
            "fake Hold-permission now",
            "fake exit-nonzero  now",
            "fake nika-attach",
            "fake stty-size  now",
            "",
        ] {
            assert!(plan(near).prints_brief, "{near:?}");
        }
    }
}
