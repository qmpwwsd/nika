//! Hooks as claude plays them: the handlers that the `--settings` JSON names for an event, an
//! `http` one posted to its URL with its headers and a `command` one run with its `args`, the body
//! on stdin, its stdout as the reply. A hook that fails is ignored, as claude does.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::net::{self, Post};

/// Where the scenarios post their hooks.
pub(crate) trait Hooks {
    /// Posts the hook of `event` with `body`. The reply is the JSON that the handler answered:
    /// `None` when no handler is set for the event or the hook failed. `Null` says that a command
    /// hook printed nothing (one that printed `null` reads the same).
    fn post(&mut self, event: &str, body: &Value) -> Option<Value>;
}

/// The hooks of the `--settings` JSON, over the network and over processes.
pub(crate) struct FromSettings<'a> {
    settings: Value,
    /// The environment that `allowedEnvVars` may read.
    env: &'a dyn Fn(&str) -> Option<String>,
}

impl<'a> FromSettings<'a> {
    /// The hooks of `settings`, reading variables through `env`.
    pub(crate) fn new(settings: Value, env: &'a dyn Fn(&str) -> Option<String>) -> Self {
        Self { settings, env }
    }
}

impl Hooks for FromSettings<'_> {
    /// Runs every handler of the event, one after the other, and returns the first reply.
    fn post(&mut self, event: &str, body: &Value) -> Option<Value> {
        let text = body.to_string();
        let replies: Vec<Option<Value>> = handlers(&self.settings, event)
            .map(|handler| self.run(handler, &text))
            .collect();
        replies.into_iter().flatten().next()
    }
}

impl FromSettings<'_> {
    /// One handler: `None` for a type that is not `http` or `command`, or a hook that failed.
    fn run(&self, handler: &Value, body: &str) -> Option<Value> {
        let timeout = timeout_of(handler);
        match handler["type"].as_str()? {
            "http" => self.http(handler, body, timeout),
            "command" => command(handler, body, timeout),
            _ => None,
        }
    }

    /// An `http` handler: its `headers`, with `$NAME` expanded for the `allowedEnvVars` only.
    fn http(&self, handler: &Value, body: &str, timeout: Duration) -> Option<Value> {
        let url = handler["url"].as_str()?;
        let allowed: Vec<&str> = array(&handler["allowedEnvVars"])
            .filter_map(Value::as_str)
            .collect();
        let headers = handler["headers"].as_object().into_iter().flatten();
        let headers: Vec<(String, String)> = headers
            .map(|(name, value)| Some((name.clone(), expand(value.as_str()?, &allowed, self.env))))
            .collect::<Option<_>>()?;
        let reply = net::post(&Post {
            url,
            headers: &headers,
            body,
            timeout,
        })?;
        reply_from(&reply)
    }
}

/// The handlers that the settings name for `event`, over every matcher group: no matcher is
/// looked at, since nika's settings have none.
fn handlers<'v>(settings: &'v Value, event: &str) -> impl Iterator<Item = &'v Value> {
    let groups = array(&settings["hooks"][event]);
    groups.flat_map(|group| array(&group["hooks"]))
}

/// The elements of a JSON list; none for anything else.
fn array(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// How long a hook may take when its handler gives no `timeout`.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

/// The longest `timeout` that is taken, in seconds.
const MAX_TIMEOUT_SECS: f64 = 3600.0;

/// The handler's `timeout` in seconds, which may be fractional.
fn timeout_of(handler: &Value) -> Duration {
    let seconds = handler["timeout"].as_f64().filter(|s| *s > 0.0);
    seconds
        .and_then(|s| Duration::try_from_secs_f64(s.min(MAX_TIMEOUT_SECS)).ok())
        .unwrap_or(DEFAULT_TIMEOUT)
}

/// A `command` handler in its exec form: `command` and `args`, no shell.
fn command(handler: &Value, body: &str, timeout: Duration) -> Option<Value> {
    let program = handler["command"].as_str()?;
    let args: Vec<&str> = match handler.get("args") {
        None => Vec::new(),
        Some(list) => list
            .as_array()?
            .iter()
            .map(Value::as_str)
            .collect::<Option<_>>()?,
    };
    let output = run_program(program, &args, body, timeout)?;
    // claude reads no output as `{}`, but the record must show which of the two was printed.
    if output.trim().is_empty() {
        return Some(Value::Null);
    }
    reply_from(&output)
}

/// `value` with each `$NAME` or `${NAME}` whose name is in `allowed` replaced by `env`'s value (an
/// empty text when it is unset). Any other `$NAME` stays as written, and a replacement is not
/// read again.
pub(crate) fn expand(
    value: &str,
    allowed: &[&str],
    env: &dyn Fn(&str) -> Option<String>,
) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some((before, after)) = rest.split_once('$') {
        out.push_str(before);
        match name_at(after) {
            Some((name, used)) if allowed.contains(&name) => {
                out.push_str(&env(name).unwrap_or_default());
                rest = after.get(used..).unwrap_or_default();
            }
            Some((_, used)) => {
                out.push('$');
                out.push_str(after.get(..used).unwrap_or_default());
                rest = after.get(used..).unwrap_or_default();
            }
            None => {
                out.push('$');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The variable name at the start of `text` (after a `$`) and how many bytes it takes: `NAME` or
/// `{NAME}`, a name being letters, digits and `_`, not starting with a digit.
fn name_at(text: &str) -> Option<(&str, usize)> {
    let is_name = |name: &str| {
        let mut chars = name.chars();
        let first = chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        first && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if let Some(inner) = text.strip_prefix('{') {
        let (name, _) = inner.split_once('}')?;
        return is_name(name).then_some((name, name.len() + 2));
    }
    let len = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    let name = text.get(..len)?;
    is_name(name).then_some((name, len))
}

/// The JSON that a handler's output holds: an empty output is `{}`; text that is not JSON is no
/// reply.
pub(crate) fn reply_from(output: &str) -> Option<Value> {
    let text = output.trim();
    if text.is_empty() {
        return Some(json!({}));
    }
    serde_json::from_str(text).ok()
}

/// The most output that a program may write: more is a failed hook.
const MAX_OUTPUT: u64 = 1 << 20;

/// All of `source` as text: `None` when it holds more than `cap` bytes, is not UTF-8 or cannot be
/// read. A source is read only to `cap` and one byte more, so one that never ends is cut there.
fn read_capped(source: impl Read, cap: u64) -> Option<String> {
    let mut bytes = Vec::new();
    source
        .take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if u64::try_from(bytes.len()).ok()? > cap {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// Runs `program` with `args` (no shell), `body` on its stdin, and returns its stdout when it
/// exits with 0 within `timeout` and wrote at most [`MAX_OUTPUT`] bytes of text. A program that
/// runs longer, or has no usable output, is killed.
pub(crate) fn run_program(
    program: &str,
    args: &[&str],
    body: &str,
    timeout: Duration,
) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    // The body and the output move on their own threads, so a program that reads late or writes
    // much cannot stop the other side.
    let body = body.to_owned();
    let writer = thread::spawn(move || {
        let _ = stdin.write_all(body.as_bytes());
    });
    let (sender, receiver) = mpsc::channel();
    let reader = thread::spawn(move || {
        let _ = sender.send(read_capped(stdout, MAX_OUTPUT));
    });
    let deadline = Instant::now() + timeout;
    let text = receiver.recv_timeout(timeout).ok().flatten();
    // With no usable output there is nothing to wait for: a program that still runs is killed now,
    // as one that is blocked writing more than the cap would otherwise be until the timeout.
    let deadline = if text.is_some() {
        deadline
    } else {
        Instant::now()
    };
    let succeeded = exited_in_time(&mut child, deadline);
    // The program is gone, so both threads end.
    let _ = writer.join();
    let _ = reader.join();
    text.filter(|_| succeeded)
}

/// Waits for the child to exit until `deadline`: whether it exited with 0. A child that is still
/// running then is killed and reaped.
fn exited_in_time(child: &mut Child, deadline: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};
    use std::thread;
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    use super::{FromSettings, Hooks, expand, read_capped, reply_from, run_program, timeout_of};
    use crate::testing::{TempDir, read_request, serve};

    /// The environment of the tests: the token that a header may name and a variable that it may
    /// not.
    fn env(name: &str) -> Option<String> {
        match name {
            "NIKA_HOOK_TOKEN" => Some("tok-123".to_owned()),
            "HOME" => Some("home-must-not-appear".to_owned()),
            _ => None,
        }
    }

    fn body() -> Value {
        json!({"session_id": "s", "hook_event_name": "Stop"})
    }

    #[test]
    fn pos_http_header_expands_only_allowed_env_names() {
        let allowed = ["NIKA_HOOK_TOKEN"];
        assert_eq!(expand("$NIKA_HOOK_TOKEN", &allowed, &env), "tok-123");
        assert_eq!(expand("${NIKA_HOOK_TOKEN}", &allowed, &env), "tok-123");
        assert_eq!(
            expand("Bearer $NIKA_HOOK_TOKEN.", &allowed, &env),
            "Bearer tok-123."
        );
        // Not allowed: left as written, in both forms, though the variable is set.
        assert_eq!(expand("$HOME", &allowed, &env), "$HOME");
        assert_eq!(expand("${HOME}/x", &allowed, &env), "${HOME}/x");
        assert_eq!(
            expand("$HOME and $NIKA_HOOK_TOKEN", &allowed, &env),
            "$HOME and tok-123"
        );
        // A longer name is another name.
        assert_eq!(
            expand("$NIKA_HOOK_TOKEN_2", &allowed, &env),
            "$NIKA_HOOK_TOKEN_2"
        );
    }

    #[test]
    fn neg_expand_leaves_what_is_not_a_name_and_never_reads_a_value_again() {
        let allowed = ["NIKA_HOOK_TOKEN", "NIKA_UNSET"];
        for plain in [
            "", "plain", "$", "$$", "$1", "a$ b", "${", "${}", "${A", "$-x",
        ] {
            assert_eq!(expand(plain, &allowed, &env), plain, "{plain}");
        }
        // An allowed name that is unset is an empty text.
        assert_eq!(expand("[$NIKA_UNSET]", &allowed, &env), "[]");
        // The value of a variable is not expanded again.
        let nested =
            |name: &str| (name == "NIKA_HOOK_TOKEN").then(|| "$NIKA_UNSET$HOME".to_owned());
        assert_eq!(
            expand("$NIKA_HOOK_TOKEN", &allowed, &nested),
            "$NIKA_UNSET$HOME"
        );
    }

    #[test]
    fn pos_reply_is_the_json_of_the_output() {
        assert_eq!(reply_from("{}"), Some(json!({})));
        assert_eq!(
            reply_from("  {\"a\": [1, 2]}\n"),
            Some(json!({"a": [1, 2]}))
        );
        // No output is the empty reply, as claude reads an empty body.
        assert_eq!(reply_from(""), Some(json!({})));
        assert_eq!(reply_from(" \r\n"), Some(json!({})));
    }

    #[test]
    fn neg_reply_that_is_not_json_is_no_reply() {
        for text in ["allow", "{", "{\"a\":}", "running 1 test\n{}\n"] {
            assert_eq!(reply_from(text), None, "{text}");
        }
    }

    /// Settings with one http handler for `Stop`.
    fn http_settings(port: u16) -> Value {
        json!({"hooks": {"Stop": [{"hooks": [{
            "type": "http",
            "url": format!("http://127.0.0.1:{port}/hook/Stop"),
            "headers": {"X-Nika-Hook": "$NIKA_HOOK_TOKEN", "X-Home": "$HOME"},
            "allowedEnvVars": ["NIKA_HOOK_TOKEN"],
            "timeout": 10
        }]}]}})
    }

    #[test]
    fn pos_http_hook_posts_the_body_with_the_expanded_header_and_returns_the_reply() {
        let reply = "HTTP/1.1 200 OK\r\nContent-Length: 17\r\n\r\n{\"decision\":\"ok\"}";
        let (port, server) = serve(reply, Duration::ZERO, true);
        let mut hooks = FromSettings::new(http_settings(port), &env);
        assert_eq!(hooks.post("Stop", &body()), Some(json!({"decision": "ok"})));
        let request = server.join().unwrap();
        assert!(
            request.starts_with("POST /hook/Stop HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(
            request.contains("\r\nX-Nika-Hook: tok-123\r\n"),
            "{request}"
        );
        // `$HOME` is not in `allowedEnvVars`, so it goes out as written and the value never does.
        assert!(request.contains("\r\nX-Home: $HOME\r\n"), "{request}");
        assert!(!request.contains("home-must-not-appear"), "{request}");
        assert!(request.ends_with(&body().to_string()), "{request}");
    }

    #[test]
    fn pos_http_hook_with_an_empty_2xx_body_is_the_empty_reply() {
        let (port, server) = serve("HTTP/1.1 204 No Content\r\n\r\n", Duration::ZERO, false);
        let mut hooks = FromSettings::new(http_settings(port), &env);
        assert_eq!(hooks.post("Stop", &body()), Some(json!({})));
        server.join().unwrap();
    }

    #[test]
    fn neg_http_hook_that_fails_is_ignored() {
        // 403, as the host answers a revoked token.
        let (port, server) = serve(
            "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n",
            Duration::ZERO,
            true,
        );
        let mut hooks = FromSettings::new(http_settings(port), &env);
        assert_eq!(hooks.post("Stop", &body()), None);
        server.join().unwrap();
        // A body that is not JSON.
        let (port, server) = serve(
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
            Duration::ZERO,
            true,
        );
        let mut hooks = FromSettings::new(http_settings(port), &env);
        assert_eq!(hooks.post("Stop", &body()), None);
        server.join().unwrap();
    }

    #[test]
    fn neg_event_without_a_handler_or_with_a_broken_one_is_no_reply() {
        let broken = json!({"hooks": {
            "Stop": [{"hooks": [
                {"type": "other"},
                {"type": "http"},
                {"type": "http", "url": "http://127.0.0.1:1/x", "headers": {"A": 1}},
                {"type": "command"},
                {"type": "command", "command": "x", "args": [1]},
                "text"
            ]}],
            "PreToolUse": "not a list",
            "PostToolUse": [{"hooks": "not a list"}]
        }});
        let mut hooks = FromSettings::new(broken, &env);
        for event in ["Stop", "PreToolUse", "PostToolUse", "SessionEnd", "Unknown"] {
            assert_eq!(hooks.post(event, &body()), None, "{event}");
        }
        for settings in [
            json!({}),
            json!({"hooks": []}),
            json!({"hooks": {"Stop": {}}}),
        ] {
            assert_eq!(
                FromSettings::new(settings, &env).post("Stop", &body()),
                None
            );
        }
    }

    #[test]
    fn pos_every_handler_of_an_event_runs_and_the_first_reply_counts() {
        let (first, one) = serve(
            "HTTP/1.1 500 No\r\nContent-Length: 0\r\n\r\n",
            Duration::ZERO,
            true,
        );
        let (second, two) = serve(
            "HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\n{\"b\":2}",
            Duration::ZERO,
            true,
        );
        let handler = |port: u16| json!({"type": "http", "url": format!("http://127.0.0.1:{port}/x"), "timeout": 10});
        // Two matcher groups; the first handler fails, the second answers.
        let settings = json!({"hooks": {"Stop": [
            {"hooks": [handler(first)]},
            {"matcher": "x", "hooks": [handler(second)]}
        ]}});
        let mut hooks = FromSettings::new(settings, &env);
        assert_eq!(hooks.post("Stop", &body()), Some(json!({"b": 2})));
        one.join().unwrap();
        two.join().unwrap();
    }

    /// The word that marks argv as the helper's, which is not a flag: libtest reads it as a filter.
    const MARKER: &str = "fake-claude-helper-marker";

    /// The program of the command-hook tests, which runs this test binary again. Without the marker
    /// in its argv it does nothing; with it, it does what its first word asks:
    /// `record <file> <args…>` writes its args and stdin to `<file>`, `say <file> <text>` prints
    /// `<text>` on a line of its own, `flood` prints 2 MiB and then waits for a reader that never
    /// comes, `sleep` waits, and anything else makes the test fail (a non-zero exit).
    #[test]
    fn helper_for_command_hooks() {
        let argv: Vec<String> = std::env::args().collect();
        let Some(at) = argv.iter().position(|a| a == MARKER) else {
            return;
        };
        let mut stdin = String::new();
        std::io::stdin().read_to_string(&mut stdin).unwrap();
        match argv[at + 1].as_str() {
            "record" => {
                let seen = json!({"args": &argv[at + 3..], "stdin": stdin});
                fs::write(&argv[at + 2], seen.to_string()).unwrap();
            }
            "say" => println!("\n{}", argv[at + 3]),
            "flood" => {
                let _ = std::io::stdout().lock().write_all(&vec![b'x'; 2 << 20]);
            }
            "sleep" => std::thread::sleep(Duration::from_secs(30)),
            _ => panic!("the helper was asked to fail"),
        }
    }

    /// A copy of this test binary in a folder whose name has a space. It runs the test
    /// [`helper_for_command_hooks`] when its args say so.
    fn helper_in(dir: &Path) -> PathBuf {
        let program = dir.join(format!("helper{}", std::env::consts::EXE_SUFFIX));
        fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        program
    }

    /// The args that start the helper's test and then give it `mode`, `out` and `rest`.
    fn helper_args(mode: &str, out: &Path, rest: &[&str]) -> Vec<String> {
        let name = module_path!().split_once("::").map_or("", |(_, rest)| rest);
        let mut args = vec![
            "--exact".to_owned(),
            format!("{name}::helper_for_command_hooks"),
            "--nocapture".to_owned(),
            MARKER.to_owned(),
            mode.to_owned(),
            out.to_string_lossy().into_owned(),
        ];
        args.extend(rest.iter().map(|a| (*a).to_owned()));
        args
    }

    fn as_strs(args: &[String]) -> Vec<&str> {
        args.iter().map(String::as_str).collect()
    }

    #[test]
    fn pos_command_hook_runs_args_without_a_shell_from_a_folder_with_a_space() {
        let dir = TempDir::new();
        let spaced = dir.spaced();
        let program = helper_in(&spaced);
        assert!(program.to_string_lossy().contains(' '));
        let seen = dir.path().join("seen.json");
        // Words that a shell would split, expand, quote or run.
        let sentinel = dir.path().join("ran");
        let risky = format!("; touch {}", sentinel.display());
        let rest = ["a b", "$HOME", risky.as_str(), "'q' \"d\"", "é", "*"];
        let args = helper_args("record", &seen, &rest);
        let text = "{\"session_id\":\"s\"}";
        let output = run_program(
            &program.to_string_lossy(),
            &as_strs(&args),
            text,
            Duration::from_secs(60),
        );
        assert!(output.is_some(), "the helper did not exit with 0");
        let seen: Value = serde_json::from_str(&fs::read_to_string(seen).unwrap()).unwrap();
        assert_eq!(seen["args"], json!(rest));
        assert_eq!(seen["stdin"], text);
        assert!(!sentinel.exists(), "a shell ran the args");
    }

    #[test]
    fn pos_command_hook_stdout_is_what_run_program_returns_and_its_json_line_is_the_reply() {
        let dir = TempDir::new();
        let program = helper_in(&dir.spaced());
        let reply = "{\"hookSpecificOutput\":{\"decision\":{\"behavior\":\"allow\"}}}";
        let args = helper_args("say", &dir.path().join("unused"), &[reply]);
        let output = run_program(
            &program.to_string_lossy(),
            &as_strs(&args),
            "{}",
            Duration::from_secs(60),
        )
        .expect("the helper exits with 0 and prints");
        // libtest prints its own lines around the helper's, so the reply is one line of the output.
        assert!(output.contains(&format!("\n{reply}\n")), "{output}");
        let line = output.lines().find(|l| l.starts_with('{')).unwrap();
        assert_eq!(
            reply_from(line),
            Some(json!({"hookSpecificOutput": {"decision": {"behavior": "allow"}}}))
        );
    }

    #[test]
    fn pos_command_hook_comes_from_the_settings_with_its_args() {
        let dir = TempDir::new();
        let program = helper_in(&dir.spaced());
        let seen = dir.path().join("seen.json");
        let args = helper_args("record", &seen, &["Stop"]);
        let settings = json!({"hooks": {"Stop": [{"hooks": [{
            "type": "command",
            "command": program.to_string_lossy(),
            "args": args,
            "timeout": 60
        }]}]}});
        // The output of the test binary is not JSON, so there is no reply; what the helper saw is
        // the proof that the hook ran with the body on stdin.
        assert_eq!(
            FromSettings::new(settings, &env).post("Stop", &body()),
            None
        );
        let seen: Value = serde_json::from_str(&fs::read_to_string(seen).unwrap()).unwrap();
        assert_eq!(seen["args"], json!(["Stop"]));
        assert_eq!(seen["stdin"], body().to_string());
    }

    /// `true` exits 0 and prints nothing, which the libtest helper cannot do.
    #[cfg(unix)]
    #[test]
    fn pos_command_hook_that_prints_nothing_is_told_apart_from_an_empty_object() {
        let settings = json!({"hooks": {"Stop": [{"hooks": [{
            "type": "command",
            "command": "/usr/bin/true",
            "timeout": 60
        }]}]}});

        assert_eq!(
            FromSettings::new(settings, &env).post("Stop", &body()),
            Some(Value::Null)
        );
    }

    #[test]
    fn neg_command_hook_timeout_comes_from_the_settings() {
        let dir = TempDir::new();
        let program = helper_in(&dir.spaced());
        let args = helper_args("sleep", &dir.path().join("unused"), &[]);
        let settings = json!({"hooks": {"Stop": [{"hooks": [{
            "type": "command",
            "command": program.to_string_lossy(),
            "args": args,
            "timeout": 0.5
        }]}]}});
        // The helper sleeps for 30 s and the default is 60 s: only the handler's own `timeout`,
        // read as seconds with a fraction, ends this early.
        let began = Instant::now();
        let reply = FromSettings::new(settings, &env).post("Stop", &body());
        assert_eq!(reply, None);
        assert!(began.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn neg_http_hook_timeout_comes_from_the_settings() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // A server that reads the request and never answers.
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest);
        });
        let mut settings = http_settings(port);
        settings["hooks"]["Stop"][0]["hooks"][0]["timeout"] = json!(0.3);
        let began = Instant::now();
        let reply = FromSettings::new(settings, &env).post("Stop", &body());
        assert_eq!(reply, None);
        // The default is 60 s.
        assert!(began.elapsed() < Duration::from_secs(20));
        server.join().unwrap();
    }

    #[test]
    fn pos_timeout_is_in_seconds_fractions_allowed_with_a_default_and_a_cap() {
        let of = |timeout: Value| timeout_of(&json!({"type": "http", "timeout": timeout}));
        assert_eq!(
            timeout_of(&json!({"type": "http"})),
            Duration::from_secs(60)
        );
        assert_eq!(of(json!(5)), Duration::from_secs(5));
        // The hold of a PermissionRequest that the host asks for.
        assert_eq!(of(json!(600)), Duration::from_secs(600));
        assert_eq!(of(json!(0.25)), Duration::from_millis(250));
        assert_eq!(of(json!(3600)), Duration::from_secs(3600));
    }

    #[test]
    fn neg_timeout_over_the_cap_is_the_cap_and_one_that_is_no_number_of_seconds_is_the_default() {
        let of = |timeout: Value| timeout_of(&json!({"timeout": timeout}));
        for over in [json!(3601), json!(86_400), json!(1e300), json!(u64::MAX)] {
            assert_eq!(of(over.clone()), Duration::from_secs(3600), "{over}");
        }
        for unusable in [
            json!(0),
            json!(0.0),
            json!(-1),
            json!(-0.5),
            json!("5"),
            json!(null),
            json!(true),
            json!([5]),
        ] {
            assert_eq!(of(unusable.clone()), Duration::from_secs(60), "{unusable}");
        }
    }

    #[test]
    fn pos_output_up_to_the_cap_is_read_as_text() {
        assert_eq!(read_capped("".as_bytes(), 4), Some(String::new()));
        assert_eq!(read_capped("abc".as_bytes(), 4), Some("abc".to_owned()));
        // Exactly the cap, which is bytes and not characters.
        assert_eq!(read_capped("abcd".as_bytes(), 4), Some("abcd".to_owned()));
        assert_eq!(read_capped("éé".as_bytes(), 4), Some("éé".to_owned()));
    }

    /// A reader that fails at once.
    struct Broken;

    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn neg_output_over_the_cap_or_not_text_or_unreadable_is_no_output() {
        // One byte over the cap is already too much, and the rest of a reader is not read.
        assert_eq!(read_capped("abcde".as_bytes(), 4), None);
        assert_eq!(read_capped(std::io::repeat(b'x'), 4), None);
        assert_eq!(read_capped(&[0xff, 0xfe][..], 4), None);
        assert_eq!(read_capped(Broken, 4), None);
    }

    #[test]
    fn neg_command_hook_output_over_the_cap_is_a_failure_and_ends_the_program_at_once() {
        let dir = TempDir::new();
        let program = helper_in(&dir.spaced());
        let args = helper_args("flood", &dir.path().join("unused"), &[]);
        // The helper prints 2 MiB and then blocks on the full pipe; the cap is 1 MiB. With a long
        // timeout, only an output that is judged at the cap ends this early.
        let began = Instant::now();
        let output = run_program(
            &program.to_string_lossy(),
            &as_strs(&args),
            "{}",
            Duration::from_secs(60),
        );
        assert_eq!(output, None);
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "{:?}",
            began.elapsed()
        );
    }

    #[test]
    fn neg_command_hook_that_exits_non_zero_or_is_missing_is_no_output() {
        let dir = TempDir::new();
        let program = helper_in(&dir.spaced());
        let out = dir.path().join("unused");
        let args = helper_args("fail", &out, &[]);
        let output = run_program(
            &program.to_string_lossy(),
            &as_strs(&args),
            "{}",
            Duration::from_secs(60),
        );
        assert_eq!(output, None);
        let missing = dir.path().join("no such program");
        assert_eq!(
            run_program(
                &missing.to_string_lossy(),
                &[],
                "{}",
                Duration::from_secs(5)
            ),
            None
        );
    }

    #[test]
    fn neg_command_hook_that_runs_too_long_is_killed() {
        let dir = TempDir::new();
        let program = helper_in(&dir.spaced());
        let args = helper_args("sleep", &dir.path().join("unused"), &[]);
        let began = Instant::now();
        let output = run_program(
            &program.to_string_lossy(),
            &as_strs(&args),
            "{}",
            Duration::from_millis(500),
        );
        assert_eq!(output, None);
        // The helper sleeps for 30 s; the hook did not wait for it.
        assert!(began.elapsed() < Duration::from_secs(20));
    }
}
