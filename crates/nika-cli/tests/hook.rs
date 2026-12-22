//! `nika hook` as Claude runs it: one process for each hook, which never starts a host and which
//! says nothing and ends with 0 when it cannot deliver. Every host runs in its own temp folder
//! (see `common`).

#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
mod common;

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use common::{DEADLINE, Sandbox, TestResult, hello, wait_until};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{AgentStatus, PROTO, StatusData};
use serde_json::{from_value, json};

/// Well formed tokens that no host here gave out.
const TOKEN: &str = "0101010101010101010101010101010101010101010101010101010101010101";

/// The body of a `Stop` hook.
const STOP: &str = r#"{"hook_event_name":"Stop","session_id":"s"}"#;

/// Runs `command` with `body` on its stdin and both tokens in its environment.
fn run_hook(mut command: Command, body: &str) -> TestResult<Output> {
    let mut child = command.stdin(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    // A hook that does not read its input closes the pipe first.
    match stdin.write_all(body.as_bytes()) {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => return Err(e.into()),
        _ => drop(stdin),
    }
    Ok(child.wait_with_output()?)
}

/// `nika hook <event>` in `sandbox`, as an agent's process with both tokens.
fn hook(sandbox: &Sandbox, event: &str) -> Command {
    let mut command = sandbox.nika(&["hook", event]);
    command
        .env("NIKA_HOOK_TOKEN", TOKEN)
        .env("NIKA_AGENT_TOKEN", TOKEN);
    command
}

/// Fails unless the hook ended with 0 and wrote nothing at all.
fn assert_silent(output: &Output, what: &str) {
    assert_eq!(output.status.code(), Some(0), "{what}: {output:?}");
    assert!(output.stdout.is_empty(), "{what}: {output:?}");
    assert!(output.stderr.is_empty(), "{what}: {output:?}");
}

#[test]
fn neg_nika_hook_prints_nothing_and_exits_0_without_a_host() -> TestResult {
    let sandbox = Sandbox::new()?;

    for event in ["Stop", "PermissionRequest"] {
        let body = json!({"hook_event_name": event, "session_id": "s"}).to_string();
        assert_silent(&run_hook(hook(&sandbox, event), &body)?, event);
    }
    Ok(())
}

#[test]
fn neg_nika_hook_never_starts_a_host() -> TestResult {
    let sandbox = Sandbox::new()?;
    sandbox.assert_socket_inside()?;

    assert_silent(&run_hook(hook(&sandbox, "Stop"), STOP)?, "no host");

    // A started host takes its lock at once: give one the time to do that.
    thread::sleep(Duration::from_millis(500));
    assert!(!sandbox.lock_path().exists(), "a host was started");
    assert!(sandbox.record()?.is_none(), "a host was started");
    Ok(())
}

#[test]
fn neg_nika_hook_prints_nothing_and_exits_0_on_bad_stdin_or_missing_token() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host("{}")?;
    sandbox.wait_for(&mut host)?;
    let too_long = format!(
        r#"{{"hook_event_name":"Stop","x":"{}"}}"#,
        "a".repeat(1 << 20)
    );

    for (what, body) in [
        ("empty", ""),
        ("not JSON", "stop"),
        ("not an object", "[1]"),
        ("over 1 MiB", too_long.as_str()),
    ] {
        assert_silent(&run_hook(hook(&sandbox, "Stop"), body)?, what);
    }
    for missing in ["NIKA_HOOK_TOKEN", "NIKA_AGENT_TOKEN"] {
        let mut command = hook(&sandbox, "Stop");
        command.env_remove(missing);
        assert_silent(&run_hook(command, STOP)?, missing);
    }
    for args in [&["hook"][..], &["hook", "Nope"], &["hook", "Stop", "extra"]] {
        let mut command = sandbox.nika(args);
        command
            .env("NIKA_HOOK_TOKEN", TOKEN)
            .env("NIKA_AGENT_TOKEN", TOKEN);
        assert_silent(&run_hook(command, STOP)?, &format!("{args:?}"));
    }
    // A host that answers, and refuses: the caller is no agent of it.
    assert_silent(&run_hook(hook(&sandbox, "Stop"), STOP)?, "refused");
    assert!(host.running()?);
    Ok(())
}

/// A copy of the program at `original` in `folder`.
fn copy_into(folder: &Path, original: &str) -> TestResult<PathBuf> {
    let original = Path::new(original);
    let copy = folder.join(original.file_name().ok_or("a program with no file name")?);
    fs::copy(original, &copy)?;
    Ok(copy)
}

#[test]
fn pos_s12_h2_from_a_folder_with_a_space() -> TestResult {
    const KEY: &str = "2222222222222222";
    let sandbox = Sandbox::new()?;
    let project = sandbox.root().join("project");
    let folder = sandbox.root().join("dir with space");
    fs::create_dir_all(&project)?;
    fs::create_dir_all(&folder)?;
    let nika = copy_into(&folder, env!("CARGO_BIN_EXE_nika"))?;
    copy_into(&folder, env!("CARGO_BIN_EXE_fake-claude"))?;
    let config = json!({
        "idle_ms": 60_000,
        "projects": [[KEY, project]],
        "transport": "h2",
    });
    let mut host = sandbox.host_from(&nika, &config.to_string())?;
    let mut client = sandbox.wait_for(&mut host)?.connect()?;
    hello(&mut client, PROTO)?;

    client.call(
        OpName::AgentSpawn,
        json!({
            "project": KEY,
            "name": "worker",
            "model": "claude-haiku-5-5",
            "brief": "say hello",
        }),
    )?;

    // Only a `Stop` hook gives this, and this host's agents post none: it came by `nika hook`.
    let mut rows = Vec::new();
    wait_until(DEADLINE, || {
        thread::sleep(Duration::from_millis(50));
        let data = client.call(OpName::Status, json!({}))?;
        rows = from_value::<StatusData>(data)?.agents;
        Ok(rows
            .iter()
            .any(|row| row.status == AgentStatus::Waiting && row.reason == "hook:Stop"))
    })
    .map_err(|e| format!("{e}: {rows:?}").into())
}
