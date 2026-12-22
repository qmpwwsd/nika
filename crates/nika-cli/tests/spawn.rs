//! `nika spawn` as a process: what it refuses, what it prints, and what a command that runs inside
//! an agent may do. Every host runs in its own temp folder (see `common`).

#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
mod common;
#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
#[path = "common/project.rs"]
mod project;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use common::{HostProcess, Sandbox, TestResult};
use fake_claude::brief_line;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{AgentStatus, ClientKind, HelloArgs, PROTO};
use nika_platform::procinfo::own_exe_realpath;
use project::{MODEL, project, rows, run_in, spawn, spawned_id, wait_for_line};
use serde_json::json;

/// The one line of a usage error.
const USAGE_LINE: &str =
    "nika: usage: nika <status [--json] | spawn <name> <model> <brief> | help | --version>\n";

/// Far above any wait here, so no host idles out during a test.
const NEVER_IDLE_MS: u64 = 60_000;

/// How long a host must be seen not to appear before a test believes that none was started.
const SETTLE: Duration = Duration::from_millis(500);

/// Long enough after the script's start that a turn that nothing holds has ended.
const PAST_THE_TURN: Duration = Duration::from_millis(1500);

/// A hold that outlives [`PAST_THE_TURN`] and ends well within a test's deadline.
const HOLD_MS: u64 = 4_000;

/// A host that knows the one project `folder`.
fn host_with_a_project(sandbox: &Sandbox) -> TestResult<(HostProcess, PathBuf)> {
    let (folder, key) = project(sandbox, "project")?;
    let config = json!({"idle_ms": NEVER_IDLE_MS, "projects": [[key, folder]]});
    let mut host = sandbox.host(&config.to_string())?;
    sandbox.wait_for(&mut host)?;
    Ok((host, folder))
}

/// Fails unless the command ended with `code`, printed nothing and said one line, which is
/// returned.
fn refused(ran: &project::Ran, code: i32) -> &str {
    assert_eq!(ran.code, Some(code), "{ran:?}");
    assert_eq!(ran.stdout, "", "{ran:?}");
    assert_eq!(ran.stderr.lines().count(), 1, "{ran:?}");
    assert!(ran.stderr.starts_with("nika: "), "{ran:?}");
    &ran.stderr
}

/// Fails if a host of `sandbox` was started. A started host takes its lock at once, so give one
/// the time to do that.
fn assert_no_host(sandbox: &Sandbox) -> TestResult {
    thread::sleep(SETTLE);
    assert!(!sandbox.lock_path().exists(), "a host was started");
    assert!(sandbox.record()?.is_none(), "a host was started");
    Ok(())
}

#[test]
fn neg_spawn_usage_exits_2() -> TestResult {
    let sandbox = Sandbox::new()?;

    for args in [
        &["spawn"][..],
        &["spawn", "a", MODEL],
        &["spawn", "a", MODEL, "-", "x"],
    ] {
        let ran = run_in(sandbox.nika(args), &sandbox.root(), b"")?;

        assert_eq!(ran.code, Some(2), "{ran:?}");
        assert_eq!(ran.stdout, "", "{ran:?}");
        assert_eq!(ran.stderr, USAGE_LINE, "{args:?}");
    }
    assert!(!sandbox.state_dir().exists(), "nothing was started");
    Ok(())
}

#[test]
fn neg_spawn_brief_file_missing_or_over_64_kib_exits_3() -> TestResult {
    let sandbox = Sandbox::new()?;
    sandbox.assert_socket_inside()?;
    let folder = sandbox.root();
    let long = "a ".repeat(32_768) + "a";
    assert_eq!(long.len(), 65_537);
    fs::write(folder.join("long.md"), &long)?;
    fs::write(folder.join("binary.md"), [b'a', b' ', 0xff])?;
    fs::create_dir(folder.join("folder.md"))?;

    for (source, input) in [
        ("missing.md", &b""[..]),
        ("long.md", b""),
        ("binary.md", b""),
        ("folder.md", b""),
        ("-", long.as_bytes()),
        ("-", &[b'a', b' ', 0xff]),
    ] {
        let ran = run_in(
            sandbox.nika(&["spawn", "worker", MODEL, source]),
            &folder,
            input,
        )?;

        let said = refused(&ran, 3);
        assert!(said.contains("brief"), "{source}: {said}");
        assert!(!said.contains("a a a"), "the brief is in the line: {said}");
    }
    // The brief is read first: a brief that is refused starts no host.
    assert_no_host(&sandbox)
}

#[test]
fn pos_spawn_from_a_brief_file_prints_one_line_and_the_brief_reaches_claude() -> TestResult {
    let sandbox = Sandbox::new()?;
    let (_host, folder) = host_with_a_project(&sandbox)?;
    let brief = "a brief that comes from a file\nwith a second line é\n";
    fs::write(folder.join("brief.md"), brief)?;

    let ran = run_in(
        sandbox.nika(&["spawn", "worker", MODEL, "brief.md"]),
        &folder,
        b"",
    )?;

    spawned_id(&ran, "worker")?;
    let line = brief_line(brief);
    wait_for_line(&folder.join("fake-claude.out"), |have| have == line)
}

#[test]
fn neg_spawn_in_an_unknown_folder_exits_3_not_found() -> TestResult {
    let sandbox = Sandbox::new()?;
    let (_host, _folder) = host_with_a_project(&sandbox)?;
    let (elsewhere, _key) = project(&sandbox, "elsewhere")?;

    let ran = spawn(&sandbox, &elsewhere, "worker", "say hello")?;

    assert!(refused(&ran, 3).contains("not found"), "{ran:?}");
    assert_eq!(rows(&sandbox)?, []);
    Ok(())
}

#[test]
fn neg_spawn_that_the_host_refuses_exits_3_and_says_what_to_do() -> TestResult {
    let sandbox = Sandbox::new()?;
    let (_host, folder) = host_with_a_project(&sandbox)?;

    let one_word = spawn(&sandbox, &folder, "worker", "update")?;
    spawned_id(&spawn(&sandbox, &folder, "worker", "say hello")?, "worker")?;
    let taken = spawn(&sandbox, &folder, "worker", "say hello")?;

    let said = refused(&one_word, 3);
    assert!(said.contains("more than one word"), "{said}");
    assert!(!said.contains("update"), "the brief is in the line: {said}");
    let said = refused(&taken, 3);
    assert!(said.contains("pick another name"), "{said}");
    Ok(())
}

#[test]
fn pos_help_lists_spawn() -> TestResult {
    let sandbox = Sandbox::new()?;

    let ran = run_in(sandbox.nika(&["help"]), &sandbox.root(), b"")?;

    assert_eq!(ran.code, Some(0), "{ran:?}");
    assert!(
        ran.stdout.contains("nika spawn <name> <model> <brief>"),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn neg_cli_inside_an_agent_never_starts_a_host() -> TestResult {
    let sandbox = Sandbox::new()?;
    sandbox.assert_socket_inside()?;

    // Whatever the value holds, an empty one too.
    for token in ["", "x", &"0".repeat(64)] {
        for args in [&["status"][..], &["spawn", "worker", MODEL, "-"]] {
            let mut command = sandbox.nika(args);
            command.env("NIKA_AGENT_TOKEN", token);

            let ran = run_in(command, &sandbox.root(), b"say hello")?;

            assert_eq!(refused(&ran, 1), "nika: no host answers\n", "{args:?}");
        }
    }

    assert_no_host(&sandbox)
}

#[test]
fn pos_cli_inside_an_agent_reaches_a_host_that_runs() -> TestResult {
    let sandbox = Sandbox::new()?;
    let (_host, _folder) = host_with_a_project(&sandbox)?;
    let mut command = sandbox.nika(&["status"]);
    command.env("NIKA_AGENT_TOKEN", "x");

    let ran = run_in(command, &sandbox.root(), b"")?;

    assert_eq!(ran.code, Some(0), "{ran:?}");
    assert_eq!(ran.stdout, "No agents.\n");
    Ok(())
}

/// Carried item 10: the host that a command starts gets none of the command's other variables.
/// Linux only, where another process of the user can read `environ`.
#[cfg(target_os = "linux")]
#[test]
fn neg_host_environ_holds_only_keep_list_names() -> TestResult {
    use nika_platform::process::HOST_ENV_KEEP;

    let sandbox = Sandbox::new()?;
    sandbox.assert_socket_inside()?;
    let mut command = sandbox.nika(&["status"]);
    command
        .env("NIKA_HOOK_TOKEN", "x")
        .env("NIKA_TEST_CANARY", "x");

    let ran = run_in(command, &sandbox.root(), b"")?;

    assert_eq!(ran.code, Some(0), "{ran:?}");
    let started = sandbox.record()?.ok_or("status left no host behind")?;
    sandbox.assert_inside(&started);
    let environ = fs::read(format!("/proc/{}/environ", started.pid))?;
    let names: Vec<String> = environ
        .split(|byte| *byte == 0)
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let name = pair.split(|byte| *byte == b'=').next().unwrap_or_default();
            String::from_utf8_lossy(name).into_owned()
        })
        .collect();
    // The read was not an empty one: a variable the host keeps is there.
    assert!(
        names.iter().any(|name| name == "XDG_STATE_HOME"),
        "{names:?}"
    );
    for name in &names {
        assert!(
            HOST_ENV_KEEP.contains(&name.as_str()),
            "{name} in {names:?}"
        );
    }
    Ok(())
}

/// Spawns a fake claude that asks for a permission, and returns its id and the path of its record
/// once no answer has come. A permission request leaves the row as it is (E5 gives it a status),
/// so the hold shows in the script: it asks at 300 ms and ends the turn at 1 s, once it has its
/// answer.
fn spawn_a_held_agent(sandbox: &Sandbox, folder: &Path) -> TestResult<(String, PathBuf)> {
    let id = spawned_id(
        &spawn(sandbox, folder, "worker", "fake hold-permission now")?,
        "worker",
    )?;
    let out = folder.join("fake-claude.out");
    wait_for_line(&out, |line| line.starts_with("posted UserPromptSubmit "))?;
    thread::sleep(PAST_THE_TURN);
    let before = fs::read_to_string(&out)?;
    assert!(!before.contains("posted PermissionRequest "), "{before}");
    assert!(!before.contains("permission-reply"), "{before}");
    let held = rows(sandbox)?;
    assert!(
        held.iter().all(|row| row.status == AgentStatus::Working),
        "{held:?}"
    );
    Ok((id, out))
}

/// Carried item 5: an agent waits in a permission request, the app shuts the host down with
/// `end_agents`, the host lets the hold go and exits. The proof is the host's own log: it ends the
/// agent as soon as it has answered, so the agent may die before it records the answer.
#[test]
fn pos_shutdown_with_end_agents_releases_the_hold_and_stops() -> TestResult {
    let sandbox = Sandbox::new()?;
    let (folder, key) = project(&sandbox, "project")?;
    let config = json!({
        "idle_ms": NEVER_IDLE_MS,
        "projects": [[key, folder]],
        // This test binary is the desktop app's stand-in.
        "app_exe": own_exe_realpath()?,
    });
    let mut host = sandbox.host(&config.to_string())?;
    let mut app = sandbox.wait_for(&mut host)?.connect()?;
    app.hello(&HelloArgs {
        proto: PROTO,
        client: ClientKind::App,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: None,
    })?;
    let (id, _out) = spawn_a_held_agent(&sandbox, &folder)?;

    let ended = app.call(OpName::Shutdown, json!({"end_agents": true}))?;

    assert_eq!(ended, json!({}));
    host.exits_cleanly()?;
    let log = fs::read_to_string(sandbox.state_dir().join("logs").join("host.log"))?;
    let released = format!("hold_released agent={id} why=host-exit");
    assert!(log.contains(&released), "{log}");
    Ok(())
}

/// A hold that ends by its time answers `{}`, and the agent lives on to record it. At a shutdown
/// the host ends its agents as soon as it has answered, so no such record can be asked for there.
fn a_held_request_is_answered_empty(transport: &str) -> TestResult {
    let sandbox = Sandbox::new()?;
    let (folder, key) = project(&sandbox, "project")?;
    let config = json!({
        "idle_ms": NEVER_IDLE_MS,
        "projects": [[key, folder]],
        "transport": transport,
        "hold_ms": HOLD_MS,
    });
    let mut host = sandbox.host(&config.to_string())?;
    sandbox.wait_for(&mut host)?;

    let (_id, out) = spawn_a_held_agent(&sandbox, &folder)?;

    wait_for_line(&out, |line| line == "permission-reply {}")?;
    Ok(())
}

#[test]
fn pos_a_held_permission_request_over_h1_is_answered_empty() -> TestResult {
    a_held_request_is_answered_empty("h1")
}

/// Over H2 the answer is what `nika hook` printed, which the agent reads (Task 9, M4): the record
/// says `(empty)` when it printed nothing.
#[test]
fn pos_a_held_permission_request_over_nika_hook_is_answered_empty() -> TestResult {
    a_held_request_is_answered_empty("h2")
}
