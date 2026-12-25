//! The fake host's fixtures against a real host: for every op of `host_wire` in `ui/dev/ops.json`,
//! the keys at every depth and the JSON type of every value of the answer are those of the
//! fixture. Lists compare by their first element.
//!
//! The host is a program of its own: a host refuses a client of its own process, and hardens the
//! process it runs in. The test starts its own binary again for the helper below, which runs the
//! host on folders of the test's own temp folder. The helpers return `Result`, so none of them
//! needs an `unwrap`.

use std::error::Error;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::client::HostClient;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{ClientKind, HelloArgs, PROTO};
use nika_platform::channel::{Conn, ConnectError, FakeServerCheck, connect_checked};
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::{Value, json};

#[path = "support/host.rs"]
mod support;

type Outcome<T> = Result<T, Box<dyn Error>>;

/// How long a client waits for the host before a test fails instead of hanging.
const WAIT: Duration = Duration::from_secs(10);

/// Names the temp folder of the helper. Without it the helper does nothing, so that
/// `cargo test -- --ignored` starts no host.
const ROOT_VAR: &str = "NIKA_TEST_WIRE_HOST_ROOT";

/// Starts the name of the host's pipe on Windows.
const PIPE: &str = "nika-test-wire-host";

fn serve(root: &Path) -> Outcome<()> {
    let config = support::config(root, PIPE)?;
    // It looks for no other host: its folder is new.
    let none = FakeServerCheck {
        allowed: Vec::new(),
    };
    nika_host::run(config, Box::new(none))?;
    Ok(())
}

#[test]
#[ignore = "helper process: the host of the wire test, which starts it"]
fn helper_is_a_host() {
    let Some(root) = std::env::var_os(ROOT_VAR).map(PathBuf::from) else {
        return;
    };
    let ended = serve(&root).map_err(|error| error.to_string());
    assert_eq!(ended, Ok(()));
}

/// The helper as a child of the test. It ends with this value.
struct Host {
    temp: TempDir,
    child: Child,
}

impl Host {
    fn start() -> Outcome<Self> {
        let temp = TempDir::new()?;
        let root = temp.path();
        for folder in ["h", "t"] {
            fs::create_dir(root.join(folder))?;
        }
        let child = support::command(root, "helper_is_a_host", ROOT_VAR)?.spawn()?;
        Ok(Self { temp, child })
    }

    /// A connection to the host, once it listens.
    fn connect(&mut self) -> Outcome<Conn> {
        // The real check would refuse this host: it runs the test binary, not `nika`.
        let check = FakeServerCheck {
            allowed: vec![self.child.id()],
        };
        let endpoint = support::endpoint(self.temp.path(), PIPE);
        let me = current_owner()?;
        let waited = Instant::now();
        loop {
            match connect_checked(&endpoint, &me, &check) {
                Ok(conn) => return Ok(conn),
                Err(ConnectError::NotRunning)
                    if waited.elapsed() < WAIT && self.child.try_wait()?.is_none() => {}
                Err(error) => return Err(format!("{error}: {}", self.stop()?).into()),
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Ends the host and tells how it ended and what it wrote on stderr. It is stopped before
    /// the read, so the read cannot hang.
    fn stop(&mut self) -> Outcome<String> {
        // It may have ended by itself.
        let _ = self.child.kill();
        let status = self.child.wait()?;
        let mut said = String::new();
        if let Some(stderr) = self.child.stderr.as_mut() {
            stderr.read_to_string(&mut said)?;
        }
        Ok(format!("the host, {status}, said: {said}"))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read(path: &str) -> Outcome<Value> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../ui/dev")
        .join(path);
    Ok(serde_json::from_str(&fs::read_to_string(file)?)?)
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// Every difference of shape between the fake's answer and the host's, each with its place.
fn differences(at: &str, fake: &Value, real: &Value, found: &mut Vec<String>) {
    match (fake, real) {
        (Value::Object(fake), Value::Object(real)) => {
            for (key, value) in fake {
                match real.get(key) {
                    Some(other) => differences(&format!("{at}.{key}"), value, other, found),
                    None => found.push(format!("{at}.{key}: the host lacks it")),
                }
            }
            for key in real.keys().filter(|key| !fake.contains_key(*key)) {
                found.push(format!("{at}.{key}: the fixture lacks it"));
            }
        }
        (Value::Array(fake), Value::Array(real)) => match (fake.first(), real.first()) {
            (Some(fake), Some(real)) => differences(&format!("{at}[0]"), fake, real, found),
            (None, None) => {}
            (Some(_), None) => found.push(format!("{at}: empty in the host only")),
            (None, Some(_)) => found.push(format!("{at}: empty in the fixture only")),
        },
        _ if kind(fake) == kind(real) => {}
        _ => found.push(format!(
            "{at}: {} in the fixture, {} from the host",
            kind(fake),
            kind(real)
        )),
    }
}

/// Asks a real host every op of `host_wire` and returns how its answers differ from the fake's.
fn against_the_host() -> Outcome<Vec<String>> {
    let ops = read("ops.json")?;
    let wire = ops["host_wire"].as_object().ok_or("no host_wire")?;
    if wire.is_empty() {
        return Err("host_wire is empty: nothing would be compared".into());
    }
    let mut host = Host::start()?;
    let conn = host.connect()?;
    conn.set_read_timeout(Some(WAIT))?;
    conn.set_write_timeout(Some(WAIT))?;
    let mut client = HostClient::new(conn);
    client.hello(&HelloArgs {
        proto: PROTO,
        client: ClientKind::App,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: None,
    })?;
    let mut found = Vec::new();
    for (name, entry) in wire {
        let op = OpName::parse(name).ok_or_else(|| format!("no op {name}"))?;
        // An op with no fixture has the fake's answer in the list itself.
        let fake = match entry["fixture"].as_str() {
            Some(file) => read(&format!("fixtures/{file}"))?,
            None => entry
                .get("reply")
                .ok_or_else(|| format!("{name}: no fixture and no reply"))?
                .clone(),
        };
        let args = entry.get("args").cloned().unwrap_or_else(|| json!({}));
        let real = client
            .call(op, args)
            .map_err(|error| format!("{name}: {error}"))?;
        differences(name, &fake, &real, &mut found);
    }
    Ok(found)
}

#[test]
fn pos_each_fixture_has_the_shape_of_the_real_host() {
    let found = against_the_host().map_err(|error| error.to_string());
    assert_eq!(found, Ok(Vec::new()));
}

#[test]
fn neg_a_fixture_with_a_missing_or_an_extra_key_is_found() {
    let real = json!({
        "a": {"b": 1, "c": "x"}, "list": [{"d": true}], "none": null,
        "rows": [{"f": 1}], "sole": [],
    });
    let fake = json!({
        "a": {"b": "1", "e": 2}, "list": [], "none": null,
        "rows": [{"f": "1"}], "sole": [1],
    });
    let mut found = Vec::new();

    differences("op", &fake, &real, &mut found);

    assert_eq!(
        found,
        [
            "op.a.b: a string in the fixture, a number from the host",
            "op.a.e: the host lacks it",
            "op.a.c: the fixture lacks it",
            "op.list: empty in the fixture only",
            "op.rows[0].f: a string in the fixture, a number from the host",
            "op.sole: empty in the host only",
        ]
    );
    let mut same = Vec::new();
    differences("op", &real, &real, &mut same);
    assert_eq!(same, Vec::<String>::new());
}
