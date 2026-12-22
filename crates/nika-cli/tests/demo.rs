//! The E1 demo (spec 9), once over each transport: `nika spawn` starts the scripted stand-in for
//! claude, and `nika status` shows it working and then waiting, from the hooks it posts. With it,
//! the S22 canary: nothing of a hook body, a brief or a token reaches the state folder.
//!
//! Over H2 each hook is a `nika hook` run inside the agent, and the host tells who it is from the
//! real process tree and its own table.

#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
mod common;
#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
#[path = "common/project.rs"]
mod project;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use common::{HostProcess, Sandbox, TestResult};
use nika_kernel::proto::AgentStatus;
use project::{project, rows, run_in, spawn, spawned_id, wait_for_line};
use serde_json::json;

/// Far above any wait here, so the host does not idle out during a test.
const NEVER_IDLE_MS: u64 = 60_000;

/// How long the demo has from the spawn to the end of the agent's turn.
const DEMO_DEADLINE: Duration = Duration::from_secs(10);

/// A host that knows the projects `names`, with `transport`.
fn start(
    sandbox: &Sandbox,
    transport: &str,
    names: &[&str],
) -> TestResult<(HostProcess, Vec<(PathBuf, String)>)> {
    let projects = names
        .iter()
        .map(|name| project(sandbox, name))
        .collect::<TestResult<Vec<_>>>()?;
    let pairs: Vec<_> = projects
        .iter()
        .map(|(folder, key)| json!([key, folder]))
        .collect();
    let config = json!({"idle_ms": NEVER_IDLE_MS, "projects": pairs, "transport": transport});
    let mut host = sandbox.host(&config.to_string())?;
    sandbox.wait_for(&mut host)?;
    Ok((host, projects))
}

/// Asks for the rows every 50 ms until the agent `id` waits after its `Stop` hook, and gives each
/// status and reason it was seen with, in the order they came.
fn watch_until_stopped(sandbox: &Sandbox, id: &str) -> TestResult<Vec<(AgentStatus, String)>> {
    let start = Instant::now();
    let mut seen: Vec<(AgentStatus, String)> = Vec::new();
    loop {
        if let Some(row) = rows(sandbox)?.into_iter().find(|row| row.id.as_str() == id) {
            let now = (row.status, row.reason);
            if seen.last() != Some(&now) {
                seen.push(now.clone());
            }
            if now == (AgentStatus::Waiting, "hook:Stop".to_owned()) {
                return Ok(seen);
            }
        }
        if start.elapsed() > DEMO_DEADLINE {
            return Err(format!("the turn never ended; seen: {seen:?}").into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

#[allow(
    clippy::print_stdout,
    reason = "the demo's rows are its output, shown by the CI Demo step; it stays with the demo"
)]
fn demo(transport: &str) -> TestResult {
    let sandbox = Sandbox::new()?;
    let (_host, projects) = start(&sandbox, transport, &["project"])?;

    let ran = spawn(&sandbox, &projects[0].0, "demo", "say hello")?;
    let id = spawned_id(&ran, "demo")?;
    let seen = watch_until_stopped(&sandbox, &id)?;

    println!("demo over {transport}: {seen:?}");
    assert!(
        seen.iter().any(|(status, reason)| {
            *status == AgentStatus::Working
                && (reason == "hook:UserPromptSubmit" || reason == "hook:PreToolUse")
        }),
        "the agent was never seen working by a hook: {seen:?}"
    );
    Ok(())
}

#[test]
fn pos_demo_h1_status_shows_working_then_waiting_from_hooks() -> TestResult {
    demo("h1")
}

#[test]
fn pos_demo_h2_status_shows_working_then_waiting_from_hooks() -> TestResult {
    demo("h2")
}

#[test]
fn pos_status_text_header_per_project() -> TestResult {
    let sandbox = Sandbox::new()?;
    let (_host, projects) = start(&sandbox, "h1", &["one", "two"])?;
    for (folder, _) in &projects {
        spawned_id(&spawn(&sandbox, folder, "demo", "say hello")?, "demo")?;
    }

    let ran = run_in(sandbox.nika(&["status"]), &sandbox.root(), b"")?;

    assert_eq!(ran.code, Some(0), "{ran:?}");
    let lines: Vec<&str> = ran.stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{}", ran.stdout);
    for (_, key) in &projects {
        let header = lines.iter().position(|line| line == key);
        let next = header.and_then(|at| lines.get(at + 1));
        assert!(
            next.is_some_and(|line| line.starts_with("  demo ")),
            "{}",
            ran.stdout
        );
    }
    Ok(())
}

/// Every regular file below `folder`. A link is not followed (`run/bin/nika` leads to the program
/// itself) and a socket holds nothing to read.
fn files_below(folder: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let kind = fs::symlink_metadata(&path)?.file_type();
        if kind.is_dir() {
            files_below(&path, found)?;
        } else if kind.is_file() {
            found.push(path);
        }
    }
    Ok(())
}

/// Whether `bytes` hold `text`.
fn holds(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

/// The longest run of hex digits in `bytes`.
fn longest_hex_run(bytes: &[u8]) -> usize {
    bytes
        .split(|byte| !byte.is_ascii_hexdigit())
        .map(<[u8]>::len)
        .max()
        .unwrap_or(0)
}

#[test]
fn neg_s22_log_and_state_hold_no_hook_body_brief_or_token_after_a_canary_session() -> TestResult {
    let sandbox = Sandbox::new()?;
    let (host, projects) = start(&sandbox, "h1", &["project"])?;
    let folder = &projects[0].0;
    let brief = "fake canary-secret now";
    // Assembled from its parts, so no source file holds it.
    let hex = "0123456789abcdef".repeat(2);
    let canary = ["sk", "ant", "api03", "nikacanary", hex.as_str()].join("-");
    assert_eq!(canary, fake_claude::canary());

    let id = spawned_id(&spawn(&sandbox, folder, "demo", brief)?, "demo")?;
    watch_until_stopped(&sandbox, &id)?;

    // The session ran and the canary reached the host: the host answered the hook that held it.
    wait_for_line(&folder.join("fake-claude.out"), |line| {
        line.starts_with("posted PreToolUse ") && line != "posted PreToolUse failed"
    })?;
    // The host is gone before its files are read, so all of them are written and none is locked.
    drop(host);
    let log_path = sandbox.state_dir().join("logs").join("host.log");
    let log = fs::read_to_string(&log_path)?;
    assert!(log.contains(&format!("agent_started id={id} ")), "{log}");
    let mut files = Vec::new();
    files_below(&sandbox.state_dir(), &mut files)?;
    assert!(files.contains(&log_path), "{files:?}");

    for file in files {
        let bytes = fs::read(&file)?;
        let name = file.display();
        assert!(!holds(&bytes, &canary), "the canary is in {name}");
        assert!(!holds(&bytes, brief), "the brief is in {name}");
        assert!(
            longest_hex_run(&bytes) < 64,
            "a run of 64 hex characters, such as a token, is in {name}"
        );
    }
    Ok(())
}
