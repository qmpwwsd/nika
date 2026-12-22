//! The whole program, with a recording hook sink in place of the network and a clock that records
//! what it was asked to wait for: no test here sleeps or opens a socket.

use std::cell::RefCell;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::hooks::Hooks;
use crate::scenario::Clock;
use crate::testing::{Echo, Lines, SESSION, TempDir, argv, full};
use crate::{OUT_FILE, brief_line, canary, run_args};

/// The folder that the bodies name.
const CWD: &str = "a project";

/// What the hooks posted, in order.
type Posted = Rc<RefCell<Vec<(String, Value)>>>;

/// A hook sink that keeps what it is given and answers from `reply`.
struct Recorder {
    posted: Posted,
    reply: fn(&str) -> Option<Value>,
}

impl Hooks for Recorder {
    fn post(&mut self, event: &str, body: &Value) -> Option<Value> {
        self.posted
            .borrow_mut()
            .push((event.to_owned(), body.clone()));
        (self.reply)(event)
    }
}

/// A clock that asks for no time and keeps the times it was asked for.
#[derive(Default)]
struct Waits(Vec<u64>);

impl Clock for Waits {
    fn wait_until(&mut self, ms: u64) {
        self.0.push(ms);
    }
}

/// Every hook gets the empty reply.
#[allow(
    clippy::unnecessary_wraps,
    reason = "a reply function has the signature of `Recorder::reply`"
)]
fn empty(_: &str) -> Option<Value> {
    Some(json!({}))
}

/// Every hook fails.
fn failing(_: &str) -> Option<Value> {
    None
}

/// What one run did.
struct Played {
    code: u8,
    posted: Vec<(String, Value)>,
    waits: Vec<u64>,
    lines: Vec<String>,
    errors: Vec<String>,
}

impl Played {
    fn events(&self) -> Vec<&str> {
        self.posted
            .iter()
            .map(|(event, _)| event.as_str())
            .collect()
    }
}

/// Runs fake-claude on the argv of nika with `brief`, `input` on its stdin and `reply` as the
/// hooks' answers.
fn play(brief: &str, input: &str, reply: fn(&str) -> Option<Value>) -> Played {
    play_argv(&full("{}", brief), input, reply)
}

fn play_argv(args: &[OsString], input: &str, reply: fn(&str) -> Option<Value>) -> Played {
    let posted = Posted::default();
    let recorder = Recorder {
        posted: Rc::clone(&posted),
        reply,
    };
    let (mut clock, mut out) = (Waits::default(), Lines::default());
    let code = run_args(
        args,
        Path::new(CWD),
        &mut input.as_bytes(),
        |_settings| recorder,
        &mut clock,
        &mut out,
    );
    let posted = posted.borrow().clone();
    Played {
        code,
        posted,
        waits: clock.0,
        lines: out.lines,
        errors: out.errors,
    }
}

#[test]
fn pos_say_hello_posts_the_four_events_in_order() {
    let played = play("say hello", "", empty);
    assert_eq!(
        played.events(),
        ["UserPromptSubmit", "PreToolUse", "PostToolUse", "Stop"]
    );
    // The times come from the script, and the run did not wait for any of them.
    assert_eq!(played.waits, [0, 300, 350, 1000]);
    // The input ended with no `/exit`: no SessionEnd.
    assert_eq!(played.code, 0);
}

#[test]
fn pos_each_body_names_the_session_the_event_and_the_folder() {
    let played = play("say hello", "", empty);
    for (event, body) in &played.posted {
        assert_eq!(body["session_id"], SESSION, "{event}");
        assert_eq!(body["hook_event_name"], event.as_str());
        assert_eq!(body["cwd"], CWD);
    }
    let by = |event: &str| &played.posted.iter().find(|(e, _)| e == event).unwrap().1;
    assert_eq!(by("UserPromptSubmit")["prompt"], "say hello");
    assert_eq!(by("PreToolUse")["tool_name"], "Bash");
    assert_eq!(
        by("PreToolUse")["tool_input"],
        json!({"command": "echo hello"})
    );
    assert_eq!(by("Stop")["background_tasks"], json!([]));
}

#[test]
fn pos_background_task_stops_with_b1() {
    let played = play("fake background-task now", "", empty);
    assert_eq!(played.events(), ["UserPromptSubmit", "Stop"]);
    assert_eq!(
        played.posted[1].1["background_tasks"],
        json!([{"id": "b1"}])
    );
}

#[test]
fn pos_hold_permission_prints_the_reply_it_waited_for() {
    #[allow(
        clippy::unnecessary_wraps,
        reason = "a reply function has the signature of `Recorder::reply`"
    )]
    fn allow(event: &str) -> Option<Value> {
        let decision = json!({"hookSpecificOutput": {"decision": {"behavior": "allow"}}});
        Some(if event == "PermissionRequest" {
            decision
        } else {
            json!({})
        })
    }
    let played = play("fake hold-permission now", "", allow);
    assert_eq!(
        played.events(),
        ["UserPromptSubmit", "PermissionRequest", "Stop"]
    );
    let reply = "{\"hookSpecificOutput\":{\"decision\":{\"behavior\":\"allow\"}}}";
    assert_eq!(
        played.lines,
        [
            "posted UserPromptSubmit {}".to_owned(),
            format!("posted PermissionRequest {reply}"),
            format!("permission-reply {reply}"),
            "posted Stop {}".to_owned(),
        ]
    );
}

#[test]
fn pos_hold_permission_with_a_hook_that_printed_nothing_records_empty() {
    #[allow(
        clippy::unnecessary_wraps,
        reason = "a reply function has the signature of `Recorder::reply`"
    )]
    fn nothing(_: &str) -> Option<Value> {
        Some(Value::Null)
    }
    let played = play("fake hold-permission now", "", nothing);
    assert!(
        played
            .lines
            .contains(&"permission-reply (empty)".to_owned()),
        "{:?}",
        played.lines
    );
}

#[test]
fn neg_hold_permission_with_a_failed_hook_prints_failed_and_goes_on() {
    let played = play("fake hold-permission now", "", failing);
    assert_eq!(
        played.events(),
        ["UserPromptSubmit", "PermissionRequest", "Stop"]
    );
    assert!(played.lines.contains(&"permission-reply failed".to_owned()));
}

#[test]
fn pos_exit_nonzero_exits_3_with_no_session_end_even_with_exit_waiting() {
    let played = play("fake exit-nonzero now", "/exit\n", empty);
    assert_eq!(played.events(), ["UserPromptSubmit"]);
    assert_eq!(played.code, 3);
}

#[test]
fn pos_exit_after_waits_for_its_time_and_exits_0_with_no_session_end_even_with_exit_waiting() {
    let played = play("fake exit-after 1500 ms", "/exit\n", empty);
    assert_eq!(played.events(), ["UserPromptSubmit"]);
    // The prompt at once, then the program is alive until the time the brief names.
    assert_eq!(played.waits, [0, 1500]);
    assert_eq!(played.code, 0);
}

#[test]
fn pos_the_exit_after_time_is_the_last_thing_waited_for() {
    // A time of 0 waits for nothing more than the prompt's own 0.
    let played = play("fake exit-after 0 ms", "", empty);
    assert_eq!(played.waits, [0, 0]);
    assert_eq!(played.code, 0);
}

#[test]
fn pos_canary_secret_is_the_command_of_the_pre_tool_use_hook() {
    let played = play("fake canary-secret now", "", empty);
    assert_eq!(
        played.events(),
        ["UserPromptSubmit", "PreToolUse", "PostToolUse", "Stop"]
    );
    assert_eq!(
        played.posted[1].1["tool_input"]["command"],
        canary().as_str()
    );
}

#[test]
fn pos_any_other_brief_posts_the_prompt_and_stop_and_prints_its_length_and_sha256() {
    let played = play("abc", "", empty);
    assert_eq!(played.events(), ["UserPromptSubmit", "Stop"]);
    // The first fact is the brief, before any hook; the hash is the known one of "abc".
    assert_eq!(
        played.lines[0],
        "brief 3 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(played.lines[1], "posted UserPromptSubmit {}");
}

#[test]
fn pos_the_brief_line_counts_bytes_of_the_text_as_it_is() {
    // "é" is two bytes; a dash, quotes and a newline are not touched.
    let tricky = "-x \"q\" 'r'\né";
    let line = brief_line(tricky);
    let (length, hash) = line
        .strip_prefix("brief ")
        .unwrap()
        .split_once(' ')
        .unwrap();
    assert_eq!(length, tricky.len().to_string());
    assert_eq!(length, "13");
    assert_eq!(hash.len(), 64);
    assert!(hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    // The same brief given to a run prints the same line.
    assert_eq!(play(tricky, "", empty).lines[0], line);
    assert_ne!(brief_line("é"), brief_line("e"));
}

#[test]
fn pos_no_scenario_brief_prints_no_brief_line() {
    for brief in [
        "say hello",
        "fake background-task now",
        "fake exit-nonzero now",
    ] {
        let played = play(brief, "", empty);
        assert!(
            !played.lines.iter().any(|l| l.starts_with("brief ")),
            "{brief}"
        );
    }
}

#[test]
fn pos_exit_on_slash_exit_posts_session_end() {
    for input in [
        "/exit\n",
        "/exit\r\n",
        "  /exit  \n",
        "hello\nworld\n/exit\n/exit\n",
    ] {
        let played = play("say hello", input, empty);
        assert_eq!(played.events().last(), Some(&"SessionEnd"), "{input:?}");
        assert_eq!(played.events().len(), 5, "{input:?}");
        assert_eq!(played.code, 0);
        let end = &played.posted[4].1;
        assert_eq!(end["session_id"], SESSION);
        assert_eq!(end["hook_event_name"], "SessionEnd");
        assert_eq!(end["reason"], "prompt_input_exit");
    }
}

#[test]
fn pos_exit_reads_a_last_line_with_no_newline() {
    let played = play("say hello", "/exit", empty);
    assert_eq!(played.events().last(), Some(&"SessionEnd"));
}

#[test]
fn neg_end_of_input_exits_0_with_no_session_end() {
    let played = play("say hello", "hello\n", empty);
    assert!(!played.events().contains(&"SessionEnd"));
    assert_eq!(played.code, 0);
}

#[test]
fn neg_other_lines_and_bytes_do_not_end_the_session() {
    let input = "/exit now\n/EXIT\n/quit\nexit\n\u{0}\n";
    let played = play("say hello", input, empty);
    assert!(!played.events().contains(&"SessionEnd"));
    // A line that is not UTF-8 is read as text, not as the end of the input.
    let mut bytes = b"\xff\xfe\n".to_vec();
    bytes.extend_from_slice(b"/exit\n");
    let (mut clock, mut out) = (Waits::default(), Lines::default());
    let posted = Posted::default();
    let recorder = Recorder {
        posted: Rc::clone(&posted),
        reply: empty,
    };
    let code = run_args(
        &full("{}", "say hello"),
        Path::new(CWD),
        &mut bytes.as_slice(),
        |_| recorder,
        &mut clock,
        &mut out,
    );
    assert_eq!(code, 0);
    assert_eq!(posted.borrow().last().unwrap().0, "SessionEnd");
}

#[test]
fn neg_failed_hooks_are_ignored_and_recorded_as_failed() {
    let played = play("say hello", "/exit\n", failing);
    assert_eq!(played.code, 0);
    assert_eq!(
        played.events(),
        [
            "UserPromptSubmit",
            "PreToolUse",
            "PostToolUse",
            "Stop",
            "SessionEnd"
        ]
    );
    assert_eq!(
        played.lines.first().map(String::as_str),
        Some("posted UserPromptSubmit failed")
    );
    assert_eq!(played.lines.len(), 5);
    assert!(played.lines.iter().all(|l| l.ends_with(" failed")));
}

#[test]
fn neg_unknown_flag_exits_2() {
    let mut args = full("{}", "say hello");
    args.insert(0, OsString::from("--permission-mode"));
    let played = play_argv(&args, "/exit\n", empty);
    assert_eq!(played.code, 2);
    // Nothing was posted or recorded; the one thing said is why.
    assert_eq!(played.events(), Vec::<&str>::new());
    assert_eq!(played.lines, Vec::<String>::new());
    assert_eq!(played.errors, ["unknown argument"]);
    let none = play_argv(&argv(&[]), "", empty);
    assert_eq!(none.code, 2);
    assert_eq!(none.errors, ["no `--` and brief"]);
    let help = play_argv(&argv(&["--help"]), "", empty);
    assert_eq!(help.code, 2);
    assert_eq!(help.errors, ["unknown argument"]);
}

#[test]
fn pos_out_file_records_each_posted_event_and_its_reply() {
    fn answers(event: &str) -> Option<Value> {
        match event {
            "Stop" => Some(json!({"a": [1, {"b": "line\nbreak"}]})),
            "PostToolUse" => None,
            _ => Some(json!({})),
        }
    }
    let dir = TempDir::new();
    let file = dir.path().join(OUT_FILE);
    let posted = Posted::default();
    let recorder = Recorder {
        posted: Rc::clone(&posted),
        reply: answers,
    };
    let echo = Echo::default();
    let mut report = crate::out::Report::new(file.clone(), echo.clone(), io::sink());
    let code = run_args(
        &full("{}", "say hello"),
        Path::new(CWD),
        &mut "/exit\n".as_bytes(),
        |_| recorder,
        &mut Waits::default(),
        &mut report,
    );
    assert_eq!(code, 0);
    // One line per fact, with the reply as one line of compact JSON, or `failed`.
    let lines = "posted UserPromptSubmit {}\n\
                 posted PreToolUse {}\n\
                 posted PostToolUse failed\n\
                 posted Stop {\"a\":[1,{\"b\":\"line\\nbreak\"}]}\n\
                 posted SessionEnd {}\n";
    assert_eq!(fs::read_to_string(&file).unwrap(), lines);
    // The same lines are on stdout.
    assert_eq!(echo.text(), lines);
}

#[test]
fn pos_out_file_holds_the_brief_line_and_the_permission_reply() {
    fn allow(event: &str) -> Option<Value> {
        (event == "PermissionRequest").then(|| json!({"behavior": "allow"}))
    }
    let dir = TempDir::new();
    let file = dir.path().join(OUT_FILE);
    let mut report = crate::out::Report::new(file.clone(), io::sink(), io::sink());
    let recorder = Recorder {
        posted: Posted::default(),
        reply: allow,
    };
    run_args(
        &full("{}", "fake hold-permission now"),
        Path::new(CWD),
        &mut "".as_bytes(),
        |_| recorder,
        &mut Waits::default(),
        &mut report,
    );
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("posted PermissionRequest {\"behavior\":\"allow\"}\n"),
        "{text}"
    );
    assert!(
        text.contains("permission-reply {\"behavior\":\"allow\"}\n"),
        "{text}"
    );
    // Another brief's run appends to the same file.
    let mut report = crate::out::Report::new(file.clone(), io::sink(), io::sink());
    let recorder = Recorder {
        posted: Posted::default(),
        reply: empty,
    };
    run_args(
        &full("{}", "abc"),
        Path::new(CWD),
        &mut "".as_bytes(),
        |_| recorder,
        &mut Waits::default(),
        &mut report,
    );
    let text = fs::read_to_string(&file).unwrap();
    // The file keeps the first run's lines and ends with this run's.
    assert!(
        text.starts_with("posted UserPromptSubmit failed\n"),
        "{text}"
    );
    assert!(text.contains("\nbrief 3 ba7816bf"), "{text}");
    assert!(
        text.ends_with("posted UserPromptSubmit {}\nposted Stop {}\n"),
        "{text}"
    );
}

#[test]
fn neg_a_record_that_cannot_be_written_stops_the_run_with_1() {
    let dir = TempDir::new();
    let (echo, errors) = (Echo::default(), Echo::default());
    let mut report = crate::out::Report::new(
        dir.path().join("no folder").join(OUT_FILE),
        echo.clone(),
        errors.clone(),
    );
    let recorder = Recorder {
        posted: Posted::default(),
        reply: empty,
    };
    let code = run_args(
        &full("{}", "say hello"),
        Path::new(CWD),
        &mut "".as_bytes(),
        |_| recorder,
        &mut Waits::default(),
        &mut report,
    );
    assert_eq!(code, 1);
    // Nothing reached stdout, and stderr says why, once, in one line.
    assert_eq!(echo.text(), "");
    let said = errors.text();
    assert!(
        said.starts_with("fake-claude: cannot write the record: "),
        "{said}"
    );
    assert_eq!(said.matches('\n').count(), 1, "{said}");
}

#[test]
fn pos_canary_is_assembled_from_parts_in_the_shape_of_a_key() {
    let prefix = ["sk", "ant", "api03", "nikacanary"].join("-");
    let canary = canary();
    assert!(canary.starts_with(&format!("{prefix}-")), "{canary}");
    let secret = &canary[prefix.len() + 1..];
    assert_eq!(secret.len(), 32);
    assert!(secret.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(canary, super::canary());
}
