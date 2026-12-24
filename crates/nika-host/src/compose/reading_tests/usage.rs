//! `usage.summary` over a synthetic Claude folder: its rows, and what it never holds.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nika_claude::testing::{ClaudeFixture, S1, S3};
use nika_kernel::error::ErrorCode;
use nika_kernel::ids::SessionId;
use nika_kernel::proto::{ClientKind, Request};
use nika_platform::backup::iso_stamp;
use nika_platform::testing::TempDir;
use serde_json::{Value, json};

use super::super::index::Views;
use super::super::index_tests::{Wire, agent_facts, app_facts, demo, user_facts};
use super::*;
use crate::features::index::{ClaudeSource, FakeGeneral, Index, IndexPorts, OsGit};
use crate::shared::pipeline::{ConnInfo, RequestCtx};

/// The longest a test waits for a refresh in the background.
const REFRESH_WAIT: Duration = Duration::from_secs(5);
/// What the prompt and the reply of the transcripts say.
const SECRET: &str = "secret-word";

/// A reply of a model in a session that runs in `cwd`, with its token numbers.
fn reply(cwd: &Path, id: &str, output: u64) -> Value {
    json!({
        "type": "assistant",
        "cwd": cwd,
        "timestamp": iso_stamp(SystemClock.unix_ms()),
        "message": {
            "role": "assistant",
            "id": id,
            "model": "claude-opus-5-6",
            "content": [{"type": "text", "text": format!("{SECRET} back")}],
            "usage": {"input_tokens": 1, "output_tokens": output},
        },
    })
}

/// A project session S1 with 5 output tokens, and S3 of the folder `other`, which is no
/// project, with 7.
fn transcripts(claude: &ClaudeFixture, temp: &TempDir) {
    let demo = demo(temp);
    let asked = line(&demo, &json!(SECRET));
    let _ = claude.transcript("demo", S1, &[asked, reply(&demo, "msg_1", 5)]);
    let other = temp.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let _ = claude.transcript("other", S3, &[reply(&other, "msg_2", 7)]);
}

/// The reading of a host whose records give S3 to General, with `demo` listed.
fn reading_with_general(claude: &ClaudeFixture, temp: &TempDir) -> Reading {
    let config = temp_config(temp);
    let (owner, log) = open_folders(&config.paths).unwrap();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let (projects, settings) =
        config_features(&config.paths, owner.clone(), Arc::clone(&clock), &log);
    projects.add(demo(temp).to_str().unwrap()).unwrap();
    let sessions = Arc::new(Sessions::new());
    let built = views(
        &config, &sessions, &projects, &settings, &clock, &owner, &log,
    );
    let index = Index::new(IndexPorts {
        source: Arc::new(ClaudeSource::new(claude.dir(), owner.clone(), None, None)),
        sessions,
        projects: Arc::clone(&projects),
        settings: Arc::clone(&settings),
        general: Arc::new(FakeGeneral(vec![SessionId::parse(S3).unwrap()])),
        git: Arc::new(OsGit::new(owner.clone())),
        clock: Arc::clone(&clock),
        home: None,
        temp_root: None,
    });
    let views = Views {
        index: Arc::new(index),
        ..built
    };
    reading(ReadingPorts {
        paths: config.paths.clone(),
        owner,
        claude: Some(claude.dir()),
        views: &views,
        projects,
        settings,
        clock,
        log,
    })
    .unwrap()
}

/// The first answer of a refresh that left nothing to read.
fn complete_summary(reading: &Reading) -> Value {
    let table = reading.register(OpTable::new());
    let spec = table.get(OpName::UsageSummary).unwrap();
    let args = json!({"period": "24h", "group": "project"});
    let mut ctx = RequestCtx::new(ConnInfo::test());
    ctx.req = Some(Request::new(1, "usage.summary", args));
    let start = Instant::now();
    loop {
        let answer = (spec.run)(&ctx).unwrap();
        if answer["complete"] == true && !answer["as_of"].is_null() {
            return answer;
        }
        assert!(start.elapsed() < REFRESH_WAIT, "{answer}");
        std::thread::yield_now();
    }
}

/// The label, the output tokens and the sessions of each row.
fn rows(answer: &Value) -> Vec<(String, u64, u64)> {
    let rows = answer["by"].as_array().unwrap().iter();
    rows.map(|row| {
        let label = row["label"].as_str().unwrap().to_owned();
        let output = row["output"].as_u64().unwrap();
        (label, output, row["sessions"].as_u64().unwrap())
    })
    .collect()
}

#[test]
fn pos_general_has_its_group_in_the_summary() {
    let claude = ClaudeFixture::new();
    let temp = TempDir::new().unwrap();
    transcripts(&claude, &temp);
    let reading = reading_with_general(&claude, &temp);

    let answer = complete_summary(&reading);

    let expected = [("general".to_owned(), 7, 1), ("demo".to_owned(), 5, 1)];
    assert_eq!(rows(&answer), expected, "{answer}");
}

#[test]
fn neg_only_the_app_gets_the_summary() {
    let (host, app) = running(vec![
        app_facts(),
        user_facts(),
        agent_facts(),
        agent_facts(),
    ]);
    // The facts of an agent name agent 1, which has to be in the host's table.
    host.run_agent(1, S1);
    let user = Wire::open(&host.endpoint, ClientKind::Cli, false);
    let agent = Wire::open(&host.endpoint, ClientKind::Cli, true);
    let hook = Wire::open(&host.endpoint, ClientKind::Hook, true);

    for (who, mut wire) in [("user", user), ("agent", agent), ("hook", hook)] {
        let args = json!({"period": "24h", "group": "project"});
        let answer = wire.call(OpName::UsageSummary, args);
        assert_eq!(answer, Err(ErrorCode::Forbidden), "{who}");
    }
    host.stop(app);
}

#[test]
fn neg_no_transcript_text_reaches_the_answer_or_the_ledger() {
    let claude = ClaudeFixture::new();
    let temp = TempDir::new().unwrap();
    transcripts(&claude, &temp);
    let reading = reading_with_general(&claude, &temp);

    let answer = complete_summary(&reading).to_string();

    assert!(!answer.contains(SECRET), "{answer}");
    // Nor a message id, which is only compared during a scan.
    assert!(!answer.contains("msg_"), "{answer}");
    let dir = temp_config(&temp).paths.usage_dir();
    // Each ledger is saved before the refresh ends, so both are there now.
    let kept: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|file| fs::read_to_string(file.unwrap().path()).unwrap())
        .collect();
    assert_eq!(kept.len(), 2, "one for demo and one for General");
    assert!(kept.iter().all(|text| !text.contains(SECRET)), "{kept:?}");
    assert!(kept.iter().all(|text| !text.contains("msg_")), "{kept:?}");
    assert!(kept.iter().all(|text| text.contains("claude-opus-5-6")));
}
