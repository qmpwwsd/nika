//! The connection limits of S7 against the `nika` binary: a test build of the host that takes this
//! test program for the desktop app (Ruling E), so every connection made here runs "the app" at
//! accept, and its `hello` says whether it is the app or the user.

#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
mod common;

use std::io::ErrorKind;
use std::time::{Duration, Instant};

use nika_kernel::frame::{FrameError, read_frame, write_frame};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{Answer, PROTO, Request};
use nika_platform::channel::Conn;
use nika_platform::procinfo::own_exe_realpath;
use serde_json::{Value, from_slice, json, to_vec};

use common::{DEADLINE, HostRecord, Sandbox, TestResult, wait_until};

/// Far above any wait here, so neither the host nor a connection idles out during a test that is
/// not about that.
const NEVER_IDLE_MS: u64 = 60_000;

/// A connection idle limit that a test waits for: long enough that a `hello` gets there first on
/// a loaded machine.
const CONN_IDLE_MS: u64 = 2_000;

/// How long one read waits before [`wait_closed`] looks at its deadline again.
const LOOK: Duration = Duration::from_millis(100);

/// How much sooner than [`CONN_IDLE_MS`] a close may be seen: a Windows wait ends on a system
/// timer tick, up to 16 ms early by the clock that [`Instant`] reads.
const TIMER_SLACK: Duration = Duration::from_millis(if cfg!(windows) { 16 } else { 0 });

/// The test config of a host that takes this program for the app and closes a quiet connection
/// after `conn_idle_ms`.
fn config(conn_idle_ms: u64) -> TestResult<String> {
    let app_exe = own_exe_realpath()?;
    let config = json!({
        "idle_ms": NEVER_IDLE_MS,
        "conn_idle_ms": conn_idle_ms,
        "app_exe": app_exe,
    });
    Ok(config.to_string())
}

/// Sets how long one read of `conn` waits. macOS refuses that once the host has ended the
/// connection, as it does at once with the 33rd, and then a read finds the end at once anyway.
fn read_waits(conn: &Conn, wait: Duration) -> TestResult {
    match conn.set_read_timeout(Some(wait)) {
        Err(e) if !(cfg!(target_os = "macos") && e.kind() == ErrorKind::InvalidInput) => {
            Err(e.into())
        }
        _ => Ok(()),
    }
}

/// A connection that has said nothing. Its reads give up after [`DEADLINE`].
fn connect(record: &HostRecord) -> TestResult<Conn> {
    let conn = Conn::connect(&record.endpoint())?;
    read_waits(&conn, DEADLINE)?;
    Ok(conn)
}

fn call(conn: &mut Conn, op: OpName, args: Value) -> TestResult<Answer> {
    write_frame(conn, &to_vec(&Request::new(1, op.as_str(), args))?)?;
    Ok(from_slice(&read_frame(conn)?)?)
}

/// A connection whose `hello` as `kind` the host takes.
fn welcomed(record: &HostRecord, kind: &str) -> TestResult<Conn> {
    let mut conn = connect(record)?;
    let args = json!({"proto": PROTO, "client": kind, "version": env!("CARGO_PKG_VERSION")});
    let answer = call(&mut conn, OpName::Hello, args)?;
    assert!(matches!(answer, Answer::Ok { .. }), "{answer:?}");
    Ok(conn)
}

/// Waits, up to [`DEADLINE`], until the host has ended `conn`, on which it sends nothing.
fn wait_closed(conn: &mut Conn) -> TestResult {
    read_waits(conn, LOOK)?;
    wait_until(DEADLINE, || match read_frame(conn) {
        Err(FrameError::Closed) => Ok(true),
        Err(FrameError::Io(ErrorKind::TimedOut)) => Ok(false),
        other => Err(format!("neither quiet nor closed: {other:?}").into()),
    })
}

#[test]
fn neg_the_33rd_connection_is_closed_unread() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(&config(NEVER_IDLE_MS)?)?;
    let record = sandbox.wait_for(&mut host)?;
    // Thirty ordinary slots, and the two that are kept for the app.
    let mut held = (0..32)
        .map(|_| welcomed(&record, "cli"))
        .collect::<TestResult<Vec<_>>>()?;

    let mut extra = connect(&record)?;

    // Nothing was sent, and the host has ended it.
    assert_eq!(read_frame(&mut extra), Err(FrameError::Closed));
    let answer = call(&mut held[31], OpName::Ping, json!({}))?;
    assert!(matches!(answer, Answer::Ok { .. }), "{answer:?}");
    // The refusal is in the log of the real binary, with the reason the server gives.
    let log = sandbox.state_dir().join("logs").join("host.log");
    wait_until(DEADLINE, || {
        Ok(std::fs::read_to_string(&log)
            .is_ok_and(|text| text.contains(" conn_refused reason=limit suppressed=0\n")))
    })?;
    Ok(())
}

/// Waits until the host has closed `conn`, and checks that the idle limit passed first. `since`
/// is a time before the host began to wait on `conn`.
fn wait_idle_closed(conn: &mut Conn, since: Instant) -> TestResult {
    wait_closed(conn)?;
    let quiet = since.elapsed();
    let limit = Duration::from_millis(CONN_IDLE_MS);
    assert!(
        quiet + TIMER_SLACK >= limit,
        "closed after {quiet:?}, sooner than {limit:?}"
    );
    Ok(())
}

#[test]
fn neg_idle_non_app_connection_is_closed() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(&config(CONN_IDLE_MS)?)?;
    let record = sandbox.wait_for(&mut host)?;
    // One connection at a time: a wait that was looked at after another one would seem long
    // whatever the host did.
    let since = Instant::now();
    let mut user = welcomed(&record, "cli")?;
    wait_idle_closed(&mut user, since)?;

    // A client that never says hello is not the app either.
    let since = Instant::now();
    let mut mute = connect(&record)?;
    wait_idle_closed(&mut mute, since)?;

    // The host goes on taking connections.
    welcomed(&record, "cli")?;
    Ok(())
}

#[test]
fn pos_idle_app_connection_stays_open() -> TestResult {
    let sandbox = Sandbox::new()?;
    let mut host = sandbox.host(&config(CONN_IDLE_MS)?)?;
    let record = sandbox.wait_for(&mut host)?;
    let mut app = welcomed(&record, "app")?;
    // The same program, saying it is the command line, is the user and not the app.
    let mut user = welcomed(&record, "cli")?;

    // Once the user's connection is closed for being quiet, the app's has been quiet longer.
    wait_closed(&mut user)?;

    let answer = call(&mut app, OpName::Ping, json!({}))?;
    assert!(matches!(answer, Answer::Ok { .. }), "{answer:?}");
    Ok(())
}
