//! The verified app, end to end: a real `nika _host`, with this test binary as its client. The app
//! a host takes is the program its `app_exe` names (`--test-config`, Ruling E), or else the
//! `nika-app` beside its own binary.

#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
mod common;

use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::error::ErrorCode;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{CallerKind, ClientKind, HelloArgs, HelloReply, PROTO};
use nika_platform::channel::{Conn, Endpoint};
use nika_platform::host_place::HostPlace;
use nika_platform::procinfo::own_exe_realpath;
use serde_json::{Value, json};

use common::{DEADLINE, Sandbox, TestResult, copy_program};

/// Set only by the test that runs a copy of this binary as the app: where the copy connects.
const ENDPOINT_VAR: &str = "NIKA_TEST_APP_ENDPOINT";

/// What the copy says when the host did all it asked.
const SHUT_DOWN: &str = "app-helper: the host answered the shutdown";

/// An idle limit far above any wait here, so only `shutdown` can make a host leave during a test.
/// The process a test started is killed when the test ends.
const NEVER_IDLE_MS: u64 = 60_000;

/// The test config of a host that takes `app_exe` for the app and does not idle out.
fn config(app_exe: &Path) -> String {
    json!({"idle_ms": NEVER_IDLE_MS, "app_exe": app_exe}).to_string()
}

/// Says hello as `kind`.
fn hello_as(client: &mut HostClient<Conn>, kind: ClientKind) -> Result<HelloReply, ClientError> {
    client.hello(&HelloArgs {
        proto: PROTO,
        client: kind,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: None,
    })
}

fn shutdown(client: &mut HostClient<Conn>) -> Result<Value, ClientError> {
    client.call(OpName::Shutdown, json!({"end_agents": false}))
}

/// The code of the error the host refused a call with.
fn refused(result: Result<Value, ClientError>) -> TestResult<ErrorCode> {
    match result {
        Err(ClientError::Remote(body)) => Ok(body.code),
        other => Err(format!("expected the host to refuse, got {other:?}").into()),
    }
}

#[test]
fn pos_app_client_with_the_sibling_exe_may_shutdown() -> TestResult {
    let sandbox = Sandbox::new()?;
    // This test binary is the client, so it stands in for the sibling app.
    let mut host = sandbox.host(&config(&own_exe_realpath()?))?;
    let mut app = sandbox.wait_for(&mut host)?.connect()?;

    let reply = hello_as(&mut app, ClientKind::App)?;

    assert_eq!(reply.caller.kind, CallerKind::User);
    assert_eq!((reply.caller.project, reply.caller.name), (None, None));
    assert_eq!(shutdown(&mut app)?, json!({}));
    // The idle limit is far longer than this wait and `app` is still open: `shutdown` ends the
    // host.
    host.exits_cleanly()
}

#[test]
fn neg_forbidden_shutdown_leaves_the_host_running() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(&config(&own_exe_realpath()?))?;
    let record = sandbox.wait_for(&mut host)?;
    // The app's program saying hello as `cli`: a plain user.
    let mut user = record.connect()?;
    hello_as(&mut user, ClientKind::Cli)?;

    assert_eq!(refused(shutdown(&mut user))?, ErrorCode::Forbidden);

    let mut next = record.connect()?;
    hello_as(&mut next, ClientKind::Cli)?;
    assert_eq!(next.call(OpName::Ping, json!({}))?, json!({}));
    assert!(host.running()?);
    // The host wrote the refusal down before it answered, in the log of the real binary.
    let log = fs::read_to_string(sandbox.state_dir().join("logs").join("host.log"))?;
    assert!(
        log.contains(" forbidden op=shutdown caller=user suppressed=0\n"),
        "{log}"
    );
    Ok(())
}

#[test]
fn neg_app_client_with_another_exe_is_a_plain_user() -> TestResult {
    let sandbox = Sandbox::new()?;
    let other = sandbox.root().join(format!("nika-app{EXE_SUFFIX}"));
    fs::write(&other, "")?;
    let mut host = sandbox.host(&config(&fs::canonicalize(&other)?))?;
    let mut app = sandbox.wait_for(&mut host)?.connect()?;

    assert_eq!(
        hello_as(&mut app, ClientKind::App)?.caller.kind,
        CallerKind::User
    );

    assert_eq!(refused(shutdown(&mut app))?, ErrorCode::Forbidden);
    assert_eq!(app.call(OpName::Ping, json!({}))?, json!({}));
    Ok(())
}

#[test]
fn neg_cli_client_never_gets_app_ops() -> TestResult {
    let sandbox = Sandbox::new()?;
    // The client runs the app's program, and is still not the app: it says hello as `cli`.
    let mut host = sandbox.host(&config(&own_exe_realpath()?))?;
    let mut cli = sandbox.wait_for(&mut host)?.connect()?;

    hello_as(&mut cli, ClientKind::Cli)?;

    assert_eq!(refused(shutdown(&mut cli))?, ErrorCode::Forbidden);
    Ok(())
}

/// Runs `command` to its end. It tries again while Linux says the program is still open for
/// writing: a process that another test forked while the copy was written holds it for a moment.
fn output_of(command: &mut Command) -> io::Result<Output> {
    let start = Instant::now();
    loop {
        match command.output() {
            Err(e) if e.kind() == ErrorKind::ExecutableFileBusy && start.elapsed() < DEADLINE => {
                thread::sleep(Duration::from_millis(10));
            }
            ran => return ran,
        }
    }
}

#[test]
fn pos_app_beside_the_host_binary_is_the_verified_app() -> TestResult {
    let sandbox = Sandbox::new()?;
    // Copies in a folder of the test's own: the real target folder may hold a real `nika-app`.
    let folder = sandbox.root().join("bin");
    fs::create_dir(&folder)?;
    let nika = copy_program(Path::new(env!("CARGO_BIN_EXE_nika")), &folder, "nika")?;
    let app = copy_program(&std::env::current_exe()?, &folder, "nika-app")?;
    // No `app_exe` here: the host takes its default.
    let test_config = json!({"idle_ms": NEVER_IDLE_MS}).to_string();
    let mut host = sandbox.host_from(&nika, &test_config)?;
    let record = sandbox.wait_for(&mut host)?;

    // This test process runs another program, so it is not the app. Its connection stays open, to
    // see the host close it.
    let mut elsewhere = record.connect()?;
    hello_as(&mut elsewhere, ClientKind::App)?;
    assert_eq!(refused(shutdown(&mut elsewhere))?, ErrorCode::Forbidden);

    let mut helper = Command::new(&app);
    helper
        .args(["--ignored", "--exact", "helper_is_the_app", "--nocapture"])
        .env_clear()
        .env(ENDPOINT_VAR, &record.endpoint);
    // A Windows process started with no environment at all may fail to load its libraries.
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        helper.env("SystemRoot", root);
    }
    let ran = output_of(&mut helper)?;

    // Its words too: a helper that no test name matches exits 0 without having done anything.
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains(SHUT_DOWN),
        "{}: {said}{}",
        ran.status,
        String::from_utf8_lossy(&ran.stderr)
    );
    host.exits_cleanly()?;

    // The host closed the connection that was still open, and takes no new one.
    let closed = elsewhere.call(OpName::Ping, json!({}));
    assert!(
        matches!(closed, Err(ClientError::Io(_) | ClientError::Frame(_))),
        "{closed:?}"
    );
    assert!(record.connect().is_err());
    Ok(())
}

#[test]
fn pos_a_copy_of_both_programs_in_another_folder_works() -> TestResult {
    let sandbox = Sandbox::new()?;
    // Both programs as an install has them, side by side in a folder of their own.
    let folder = sandbox.root().join("Applications");
    let nika = copy_program(Path::new(env!("CARGO_BIN_EXE_nika")), &folder, "nika")?;
    let app = copy_program(&std::env::current_exe()?, &folder, "nika-app")?;
    // No `app_exe`: the host takes the `nika-app` beside its own program.
    let test_config = json!({"idle_ms": NEVER_IDLE_MS}).to_string();
    let mut host = sandbox.host_from(&nika, &test_config)?;
    let record = sandbox.wait_for(&mut host)?;

    let mut helper = Command::new(&app);
    helper
        .args([
            "--ignored",
            "--exact",
            "helper_is_the_app_that_finds_its_host",
            "--nocapture",
        ])
        .env_clear()
        // The environment of the test's host, so the app computes the same place.
        .envs(
            sandbox
                .nika(&[])
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .env(ENDPOINT_VAR, &record.endpoint);
    let ran = output_of(&mut helper)?;

    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains(SHUT_DOWN),
        "{}: {said}{}",
        ran.status,
        String::from_utf8_lossy(&ran.stderr)
    );
    host.exits_cleanly()
}

/// The copy of this binary that is the app of an install: it finds its host itself, as the desktop
/// app does. It does nothing when no endpoint is given.
#[test]
#[ignore = "helper process of pos_a_copy_of_both_programs_in_another_folder_works, which starts it"]
fn helper_is_the_app_that_finds_its_host() -> TestResult {
    let Some(expected) = std::env::var_os(ENDPOINT_VAR) else {
        return Ok(());
    };
    let place = HostPlace::beside(&own_exe_realpath()?)?;
    // Before anything is opened: the place is the test host's, never the machine's.
    let found = match place.endpoint() {
        Endpoint::Unix(path) => path.into_os_string(),
        Endpoint::Pipe(name) => name.into(),
    };
    assert_eq!(found, expected);
    // `connect` starts no host.
    let conn = place.connect()?;
    conn.set_read_timeout(Some(DEADLINE))?;
    let mut app = HostClient::new(conn);

    let reply = hello_as(&mut app, ClientKind::App)?;

    assert_eq!(reply.caller.kind, CallerKind::User);
    assert_eq!(shutdown(&mut app)?, json!({}));
    writeln!(io::stdout(), "{SHUT_DOWN}")?;
    Ok(())
}

/// The copy of this binary that is the app: it says hello as the app and asks the host to shut
/// down. It does nothing when no endpoint is given.
#[test]
#[ignore = "helper process of pos_app_beside_the_host_binary_is_the_verified_app, which starts it"]
fn helper_is_the_app() -> TestResult {
    let Some(endpoint) = std::env::var_os(ENDPOINT_VAR) else {
        return Ok(());
    };
    let endpoint = if cfg!(windows) {
        Endpoint::Pipe(endpoint.into_string().map_err(|_| "not a pipe name")?)
    } else {
        Endpoint::Unix(endpoint.into())
    };
    let conn = Conn::connect(&endpoint)?;
    conn.set_read_timeout(Some(DEADLINE))?;
    let mut app = HostClient::new(conn);

    hello_as(&mut app, ClientKind::App)?;

    assert_eq!(shutdown(&mut app)?, json!({}));
    writeln!(io::stdout(), "{SHUT_DOWN}")?;
    Ok(())
}
