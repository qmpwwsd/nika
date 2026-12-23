//! A synthetic Claude folder for tests (rule 7): built in a temp folder, removed with the value.
//!
//! A method that cannot make its file panics: a test cannot go on without its fixture.

use std::fs;
use std::path::{Path, PathBuf};

use nika_platform::testing::TempDir;
use serde_json::Value;

use crate::dirs::ClaudeDir;

/// A session id of ones.
pub const S1: &str = "11111111-1111-4111-8111-111111111111";
/// A session id of twos.
pub const S2: &str = "22222222-2222-4222-8222-222222222222";
/// A session id of threes.
pub const S3: &str = "33333333-3333-4333-8333-333333333333";

/// A Claude folder of its own.
#[derive(Debug)]
pub struct ClaudeFixture {
    tmp: TempDir,
}

impl ClaudeFixture {
    /// An empty Claude folder.
    ///
    /// # Panics
    ///
    /// When the temp folder cannot be made.
    #[must_use]
    #[allow(
        clippy::new_without_default,
        reason = "making the folder touches the disk"
    )]
    #[allow(
        clippy::expect_used,
        reason = "a fixture that cannot be set up fails its test"
    )]
    pub fn new() -> Self {
        Self {
            tmp: TempDir::new().expect("a temp folder"),
        }
    }

    /// The folder's path.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.tmp.path()
    }

    /// The folder as the readers take it.
    #[must_use]
    pub fn dir(&self) -> ClaudeDir {
        ClaudeDir::at(self.tmp.path().to_path_buf())
    }

    /// Writes `sessions/<pid>.json`.
    pub fn registry(&self, pid: u32, json: &Value) {
        self.raw(&format!("sessions/{pid}.json"), json.to_string().as_bytes());
    }

    /// Writes `projects/<slug>/<id>.jsonl`, one value per line, and gives its path.
    #[must_use]
    pub fn transcript(&self, slug: &str, id: &str, lines: &[Value]) -> PathBuf {
        self.raw(&format!("projects/{slug}/{id}.jsonl"), &json_lines(lines))
    }

    /// Writes the meta file and the transcript of the subagent `agent` of `session`.
    pub fn subagent(&self, slug: &str, session: &str, agent: &str, meta: &Value, lines: &[Value]) {
        let base = format!("projects/{slug}/{session}/subagents/agent-{agent}");
        self.raw(&format!("{base}.meta.json"), meta.to_string().as_bytes());
        self.raw(&format!("{base}.jsonl"), &json_lines(lines));
    }

    /// Writes `bytes` to `rel` below the Claude folder, making its folders, and gives its path.
    ///
    /// # Panics
    ///
    /// When a folder or the file cannot be written.
    #[allow(
        clippy::expect_used,
        clippy::must_use_candidate,
        reason = "a fixture that cannot be set up fails its test, and the path may go unused"
    )]
    pub fn raw(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let path = self.tmp.path().join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("the fixture's folders");
        }
        fs::write(&path, bytes).expect("the fixture's file");
        path
    }
}

/// Each value on its own line.
fn json_lines(lines: &[Value]) -> Vec<u8> {
    lines
        .iter()
        .flat_map(|line| format!("{line}\n").into_bytes())
        .collect()
}
