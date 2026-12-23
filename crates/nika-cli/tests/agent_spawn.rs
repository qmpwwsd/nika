//! `agent.spawn` against a real host process: a client asks over the channel, the host starts the
//! scripted stand-in for claude in a terminal, and the table that `status` shows follows the
//! program's hooks and its exit. Every host runs in its own temp folder (see `common`) and every
//! project is a folder inside it.

#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use common::{DEADLINE, HostProcess, Sandbox, TestResult, copy_program, hello, wait_until};
use fake_claude::brief_line;
use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::error::ErrorCode;
use nika_kernel::ids::{AgentId, SessionId};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{AgentRow, AgentStatus, PROTO, StatusData};
use nika_platform::channel::Conn;
use nika_platform::paths::project_key_for;
use serde_json::{Value, from_value, json};

/// A key that no host here knows.
const UNKNOWN_KEY: &str = "3333333333333333";

/// The model of every agent here.
const MODEL: &str = "claude-haiku-5-5";

/// Far above any wait here, so the host does not idle out during a test that is not about that.
const NEVER_IDLE_MS: u64 = 60_000;

/// A host that leaves soon after it has nothing to do.
const SHORT_IDLE_MS: u64 = 300;

/// A host that knows one project, its client (which has said hello) and the folders around them.
struct World {
    // The order is the order of dropping: the connection, then the host, then the folders.
    client: HostClient<Conn>,
    host: HostProcess,
    project: PathBuf,
    /// The key of `project`.
    key: String,
    sandbox: Sandbox,
}

impl World {
    /// A host that idles out after `idle_ms`, with the stand-in for claude beside it.
    fn start(idle_ms: u64) -> TestResult<Self> {
        Self::start_in("project", idle_ms, false)
    }

    /// A host whose project is the folder `folder` of the sandbox. With `alone` the host runs from
    /// a copy of `nika` that has no stand-in for claude beside it.
    fn start_in(folder: &str, idle_ms: u64, alone: bool) -> TestResult<Self> {
        let sandbox = Sandbox::new()?;
        let project = sandbox.root().join(folder);
        fs::create_dir_all(&project)?;
        let key = key_of(&project)?;
        let config = json!({"idle_ms": idle_ms, "projects": [[key, project]]}).to_string();
        let mut host = if alone {
            sandbox.host_from(&copy_of_nika(&sandbox)?, &config)?
        } else {
            sandbox.host(&config)?
        };
        let record = sandbox.wait_for(&mut host)?;
        let mut client = record.connect()?;
        hello(&mut client, PROTO)?;
        Ok(Self {
            client,
            host,
            project,
            key,
            sandbox,
        })
    }

    /// An `agent.spawn` of `project` with the given arguments, as the host answers it.
    fn spawn_with(&mut self, args: Value) -> Result<Value, ClientError> {
        self.client.call(OpName::AgentSpawn, args)
    }

    /// An `agent.spawn` of an agent `name` of the project, with `brief`.
    fn spawn(&mut self, name: &str, brief: &str) -> Result<Value, ClientError> {
        self.spawn_with(json!({
            "project": self.key,
            "name": name,
            "model": MODEL,
            "brief": brief,
        }))
    }

    /// The agents the host lists now.
    fn rows(&mut self) -> TestResult<Vec<AgentRow>> {
        let data = self.client.call(OpName::Status, json!({}))?;
        Ok(from_value::<StatusData>(data)?.agents)
    }

    /// Waits until the row of agent `id` is one that `ready` accepts, and gives it.
    fn wait_for_row(
        &mut self,
        id: &str,
        ready: impl Fn(&AgentRow) -> bool,
    ) -> TestResult<AgentRow> {
        let mut last = Vec::new();
        let mut found = None;
        let waited = wait_until(DEADLINE, || {
            last = self.rows()?;
            found = last
                .iter()
                .find(|row| row.id.as_str() == id && ready(row))
                .cloned();
            Ok(found.is_some())
        });
        match (waited, found) {
            (Ok(()), Some(row)) => Ok(row),
            (waited, _) => {
                Err(format!("the row never came ({waited:?}); the rows are {last:?}").into())
            }
        }
    }

    /// Ends the connection and gives what is left, so a test can watch the host with no client.
    /// Bound in this order, the host is dropped (and killed) before the folders go.
    fn disconnect(self) -> (Sandbox, PathBuf, HostProcess) {
        (self.sandbox, self.project, self.host)
    }
}

/// The key the host derives for `folder`.
fn key_of(folder: &Path) -> TestResult<String> {
    Ok(project_key_for(&fs::canonicalize(folder)?)?
        .as_str()
        .to_owned())
}

/// A copy of `nika` in a folder of its own, where no stand-in for claude is beside it.
fn copy_of_nika(sandbox: &Sandbox) -> TestResult<PathBuf> {
    let original = Path::new(env!("CARGO_BIN_EXE_nika"));
    copy_program(original, &sandbox.root().join("alone"), "nika")
}

/// The text at `key` of an answer.
fn text<'a>(answer: &'a Value, key: &str) -> TestResult<&'a str> {
    Ok(answer[key].as_str().ok_or("the answer has no such text")?)
}

/// The code and the reason of the refusal `result` is, or an error when it is not one.
fn refused(result: Result<Value, ClientError>) -> TestResult<(ErrorCode, Option<String>)> {
    match result {
        Err(ClientError::Remote(body)) => Ok((body.code, body.reason)),
        other => Err(format!("the host did not refuse: {other:?}").into()),
    }
}

/// Fails unless the host lists no agent: the refusal came before anything was recorded.
fn assert_nothing_started(world: &mut World) -> TestResult {
    let rows = world.rows()?;
    assert!(rows.is_empty(), "the host listed {rows:?}");
    Ok(())
}

/// Waits until the file `path` has a line that is `line`.
fn wait_for_line(path: &Path, line: &str) -> TestResult {
    wait_until(DEADLINE, || {
        Ok(fs::read_to_string(path).is_ok_and(|text| text.lines().any(|have| have == line)))
    })
}

#[test]
fn pos_spawn_say_hello_returns_id_and_session_and_lists_the_agent() -> TestResult {
    let mut world = World::start(NEVER_IDLE_MS)?;

    let reply = world.spawn("worker", "say hello")?;

    let id = text(&reply, "id")?;
    assert!(from_value::<AgentId>(reply["id"].clone()).is_ok(), "{id}");
    assert!(from_value::<SessionId>(reply["session"].clone()).is_ok());
    assert_eq!(text(&reply, "name")?, "worker");
    // The agent is in the table as soon as the host has answered, whatever the program does next.
    let row = world.wait_for_row(id, |_| true)?;
    assert_eq!(row.project.as_str(), world.key);
    assert_eq!(row.name.as_str(), "worker");
    assert_eq!(row.model.as_str(), MODEL);
    // The program's own hooks then move it: `say hello` ends its turn after about a second.
    let waiting = world.wait_for_row(id, |row| row.status == AgentStatus::Waiting)?;
    assert_eq!(waiting.reason, "hook:Stop");
    assert_eq!(world.rows()?.len(), 1);
    Ok(())
}

#[test]
fn pos_brief_with_dash_quotes_newlines_and_unicode_reaches_claude_unchanged() -> TestResult {
    let mut world = World::start(NEVER_IDLE_MS)?;
    let brief = "-x \"quoted\" 'single'\nsecond line é 日本語 --model";

    world.spawn("worker", brief)?;

    // The stand-in writes the length and the digest of the brief it got, into its folder.
    wait_for_line(&world.project.join("fake-claude.out"), &brief_line(brief))
}

#[test]
fn pos_project_root_with_space_and_unicode() -> TestResult {
    let mut world = World::start_in("my project é 日本", NEVER_IDLE_MS, false)?;
    let brief = "a brief that no script names";

    world.spawn("worker", brief)?;

    // The program ran in the project's own folder, whatever is in its name.
    wait_for_line(&world.project.join("fake-claude.out"), &brief_line(brief))
}

#[test]
fn neg_unknown_project_is_not_found() -> TestResult {
    let mut world = World::start(NEVER_IDLE_MS)?;

    let refusal = world.spawn_with(json!({
        "project": UNKNOWN_KEY,
        "name": "worker",
        "model": MODEL,
        "brief": "say hello",
    }));

    assert_eq!(refused(refusal)?, (ErrorCode::NotFound, None));
    assert_nothing_started(&mut world)
}

#[test]
fn neg_one_word_brief_or_bad_name_or_model_is_invalid() -> TestResult {
    let mut world = World::start(NEVER_IDLE_MS)?;
    for (name, model, brief) in [
        ("worker", MODEL, "update"),
        ("Demo", MODEL, "say hello"),
        ("worker", "gpt-4", "say hello"),
    ] {
        let refusal = world.spawn_with(json!({
            "project": world.key,
            "name": name,
            "model": model,
            "brief": brief,
        }));

        assert_eq!(
            refused(refusal)?,
            (ErrorCode::Invalid, None),
            "{name} {model} {brief}"
        );
    }
    assert_nothing_started(&mut world)
}

#[test]
fn neg_unknown_arg_key_is_invalid() -> TestResult {
    let mut world = World::start(NEVER_IDLE_MS)?;

    let refusal = world.spawn_with(json!({
        "project": world.key,
        "name": "worker",
        "model": MODEL,
        "brief": "say hello",
        "rc": true,
    }));

    assert_eq!(refused(refusal)?, (ErrorCode::Invalid, None));
    assert_nothing_started(&mut world)
}

#[test]
fn neg_live_name_is_name_taken() -> TestResult {
    let mut world = World::start(NEVER_IDLE_MS)?;
    let first = world.spawn("worker", "say hello")?;

    let second = world.spawn("worker", "say hello");

    let (code, reason) = refused(second)?;
    assert_eq!(code, ErrorCode::Conflict);
    assert_eq!(reason.as_deref(), Some("name-taken"));
    let rows = world.rows()?;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].id.as_str(), text(&first, "id")?);
    Ok(())
}

#[test]
fn neg_claude_exits_at_once_is_failed_and_the_name_is_free_again() -> TestResult {
    // That the agent's tokens are taken back at the exit is seen in the host's own tests: no token
    // leaves the host, so a client cannot try one.
    let mut world = World::start(NEVER_IDLE_MS)?;

    let reply = world.spawn("worker", "fake exit-nonzero now")?;

    let row = world.wait_for_row(text(&reply, "id")?, |row| row.status == AgentStatus::Failed)?;
    assert_eq!(row.reason, "exit:3");
    // A failed agent holds no name: the same name starts another one.
    let again = world.spawn("worker", "say hello")?;
    assert_ne!(text(&again, "id")?, text(&reply, "id")?);
    Ok(())
}

#[test]
fn neg_missing_claude_is_spawn_error() -> TestResult {
    let mut world = World::start_in("project", NEVER_IDLE_MS, true)?;

    let refusal = world.spawn("worker", "say hello");

    // No program to start: the host says it cannot, with no path and no text of the OS.
    assert_eq!(refused(refusal)?, (ErrorCode::Unavailable, None));
    let rows = world.rows()?;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].status, AgentStatus::Failed);
    assert_eq!(rows[0].reason, "spawn-error");
    // The failed agent holds no name, so the same one is tried again, and refused for the same
    // reason, not as a name that is taken.
    let again = world.spawn("worker", "say hello");
    assert_eq!(refused(again)?, (ErrorCode::Unavailable, None));
    Ok(())
}

#[test]
fn pos_live_agent_keeps_the_host_up() -> TestResult {
    let mut world = World::start(SHORT_IDLE_MS)?;
    world.spawn("worker", "say hello")?;
    // `say hello` waits for input that no client of this host can send, so the agent runs until
    // the host is killed with the test.
    let (_sandbox, _project, mut host) = world.disconnect();

    thread::sleep(Duration::from_millis(SHORT_IDLE_MS * 4));

    assert!(host.running()?, "the host left while its agent ran");
    Ok(())
}

#[test]
fn pos_an_agent_that_exits_after_a_while_keeps_the_host_up_until_then_and_not_after() -> TestResult
{
    // The agent runs for 2.5 s, eight times the host's idle time: the host is up well past that
    // idle time, and when the agent has gone, the host idles out by itself.
    let mut world = World::start(SHORT_IDLE_MS)?;
    world.spawn("worker", "fake exit-after 2500 ms")?;
    let (_sandbox, _project, mut host) = world.disconnect();

    // Twice the idle time: long enough that a host that did not wait for its agent would have gone,
    // and well short of the agent's end, whatever the start of the agent cost on a slow machine.
    thread::sleep(Duration::from_millis(SHORT_IDLE_MS * 2));
    assert!(host.running()?, "the host left while its agent ran");

    host.exits_cleanly()
}

#[test]
fn pos_an_agent_that_exits_on_its_own_after_a_while_ends_with_code_0() -> TestResult {
    let mut world = World::start(NEVER_IDLE_MS)?;

    let reply = world.spawn("worker", "fake exit-after 2000 ms")?;

    let id = text(&reply, "id")?;
    // It runs first: the exit comes with the time the brief names, not with the start. The time is
    // long enough that the first look, which comes after the spawn's own reply, is not late.
    let rows = world.rows()?;
    let running = rows.iter().find(|row| row.id.as_str() == id);
    assert!(
        running.is_some_and(|row| row.status != AgentStatus::Ended),
        "{rows:?}"
    );
    // Asked slowly, at 20 a second, so the host's limit on a client's requests is not the thing
    // that is tested.
    let mut ended = None;
    wait_until(DEADLINE, || {
        thread::sleep(Duration::from_millis(50));
        ended = world
            .rows()?
            .into_iter()
            .find(|row| row.id.as_str() == id && row.status == AgentStatus::Ended);
        Ok(ended.is_some())
    })?;
    assert_eq!(ended.map(|row| row.reason).as_deref(), Some("exit:0"));
    Ok(())
}

#[test]
fn pos_the_exit_of_the_only_agent_lets_the_host_idle_out() -> TestResult {
    let mut world = World::start(SHORT_IDLE_MS)?;
    let reply = world.spawn("worker", "fake exit-nonzero now")?;
    world.wait_for_row(text(&reply, "id")?, |row| row.status == AgentStatus::Failed)?;
    let (_sandbox, _project, mut host) = world.disconnect();

    host.exits_cleanly()
}
