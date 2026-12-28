//! The scripts: which hooks each brief plays, and when, then what fake-claude does next.

use serde_json::{Value, json};

use crate::tui::Tui;

mod run;

pub(crate) use run::{Clock, RealClock, Run};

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

#[cfg(test)]
mod tests;
