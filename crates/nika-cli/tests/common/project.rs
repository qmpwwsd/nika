//! What the tests of `nika spawn` share: a project folder with the key the command derives for
//! it, a `nika` run to its end with a standard input, and the rows of `nika status --json`.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nika_kernel::proto::{AgentRow, StatusData};
use nika_platform::paths::project_key_for;
use serde_json::from_slice;

use crate::common::{DEADLINE, Sandbox, TestResult, wait_until};

/// The model of every agent here.
pub(crate) const MODEL: &str = "claude-haiku-5-5";

/// A folder `name` of the sandbox, and the key that `nika spawn`, run in it, names it by.
pub(crate) fn project(sandbox: &Sandbox, name: &str) -> TestResult<(PathBuf, String)> {
    let folder = sandbox.root().join(name);
    fs::create_dir_all(&folder)?;
    let key = project_key_for(&fs::canonicalize(&folder)?)?;
    Ok((folder, key.as_str().to_owned()))
}

/// What a finished `nika` left behind.
#[derive(Debug)]
pub(crate) struct Ran {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// Runs `command` in `folder` with `input` on its standard input, to its end. A command waits for
/// the host for a limited time only, so it ends.
pub(crate) fn run_in(mut command: Command, folder: &Path, input: &[u8]) -> TestResult<Ran> {
    let mut child = command.current_dir(folder).stdin(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    // A command that does not read all of its input closes the pipe first.
    match stdin.write_all(input) {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => return Err(e.into()),
        _ => drop(stdin),
    }
    let output = child.wait_with_output()?;
    Ok(Ran {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout)?,
        stderr: String::from_utf8(output.stderr)?,
    })
}

/// `nika spawn <name> <model> -` in `folder`, with `brief` on the standard input.
pub(crate) fn spawn(sandbox: &Sandbox, folder: &Path, name: &str, brief: &str) -> TestResult<Ran> {
    run_in(
        sandbox.nika(&["spawn", name, MODEL, "-"]),
        folder,
        brief.as_bytes(),
    )
}

/// The id in the one line `spawned <name> <id>` that `ran` printed.
pub(crate) fn spawned_id(ran: &Ran, name: &str) -> TestResult<String> {
    assert_eq!(ran.code, Some(0), "{ran:?}");
    assert_eq!(ran.stderr, "", "{ran:?}");
    let id = ran
        .stdout
        .strip_prefix(&format!("spawned {name} "))
        .and_then(|rest| rest.strip_suffix('\n'))
        .ok_or_else(|| format!("not the line of a spawn: {ran:?}"))?;
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    assert!(id.len() == 16 && id.bytes().all(hex), "{ran:?}");
    Ok(id.to_owned())
}

/// The rows of `nika status --json`.
pub(crate) fn rows(sandbox: &Sandbox) -> TestResult<Vec<AgentRow>> {
    let output = sandbox.nika(&["status", "--json"]).output()?;
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    Ok(from_slice::<StatusData>(&output.stdout)?.agents)
}

/// Waits until the file `path` has a line that `wanted` accepts.
pub(crate) fn wait_for_line(path: &Path, wanted: impl Fn(&str) -> bool) -> TestResult {
    wait_until(DEADLINE, || {
        Ok(fs::read_to_string(path).is_ok_and(|text| text.lines().any(&wanted)))
    })
    .map_err(|e| {
        format!(
            "{e}: {} holds {:?}",
            path.display(),
            fs::read_to_string(path)
        )
        .into()
    })
}
