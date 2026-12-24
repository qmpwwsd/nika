//! The history, the plugins and skills and the removed list over a running host, and the table
//! they are in. Claude's folder is a synthetic one, and nika's config and state, the project and
//! every other folder are below the host's temp folder, so no test reads or writes the real ones.
//! What a caller may not get, and what is never written or named, is in `bounds`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nika_claude::dirs::ClaudeDir;
use nika_claude::testing::{ClaudeFixture, S1, S2, S3};
use nika_kernel::base64::{decode, encode};
use nika_kernel::ops::OpName;
use nika_kernel::proto::PROTO;
use nika_platform::backup::iso_stamp;
use nika_platform::paths::real_path;
use nika_platform::testing::TempDir;
use serde_json::{Value, json};

use super::index::views;
use super::index_tests::{EVENT_WAIT, Host, Wire, app_facts, demo};
use super::reading::{Reading, ReadingPorts, reading};
use super::tests::temp_config;
use super::*;
use crate::features::sessions::PeerFacts;

mod bounds;
mod usage;

/// The ops of this part.
const OPS: [OpName; 18] = [
    OpName::UsageSummary,
    OpName::CommandsList,
    OpName::HistoryPage,
    OpName::SubagentPage,
    OpName::ImageGet,
    OpName::ReportGet,
    OpName::PluginsList,
    OpName::PluginsInfo,
    OpName::SkillsList,
    OpName::SkillsInfo,
    OpName::ItemSet,
    OpName::SkillsPreview,
    OpName::SkillsApply,
    OpName::HiddenList,
    OpName::SessionRemove,
    OpName::SessionUnhide,
    OpName::GroupRemove,
    OpName::GroupUnhide,
];

/// The text of the project skill `tidy` as it is on disk, and as an edit makes it.
const SKILL: &str = "---\nname: tidy\ndescription: Tidies up\n---\nbefore\n";
const EDITED: &str = "---\nname: tidy\ndescription: Tidies up\n---\nafter\n";

/// Lines in the transcript of S1; the one that calls a subagent and the one with the picture.
const LINES: usize = 120;
const CALL_LINE: usize = 100;
const PICTURE_LINE: usize = 110;
/// The bytes of the picture: more than one piece of it, fewer than two.
const PICTURE_LEN: usize = 300_000;

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn picture() -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(PICTURE_LEN, 7);
    bytes
}

/// A line of a transcript of a session that runs in `cwd`.
fn line(cwd: &Path, content: &Value) -> Value {
    let role = if content.is_array() && content[0]["type"] == "tool_use" {
        "assistant"
    } else {
        "user"
    };
    json!({
        "type": role,
        "cwd": cwd,
        "timestamp": iso_stamp(SystemClock.unix_ms()),
        "message": {"role": role, "content": content},
    })
}

/// The transcript of S1 in the demo project, its subagent, the sessions S2 and S3 of the folder
/// `other`, which is no project.
fn sessions_of(claude: &ClaudeFixture, temp: &TempDir) {
    let demo = demo(temp);
    let lines: Vec<Value> = (0..LINES)
        .map(|n| {
            let content = match n {
                CALL_LINE => json!([{
                    "type": "tool_use", "id": "toolu_1", "name": "Agent",
                    "input": {"prompt": "look"},
                }]),
                PICTURE_LINE => json!([{
                    "type": "image",
                    "source": {
                        "type": "base64", "media_type": "image/png", "data": encode(&picture()),
                    },
                }]),
                _ => json!(format!("m{n}")),
            };
            line(&demo, &content)
        })
        .collect();
    let _ = claude.transcript("demo", S1, &lines);
    let meta = json!({"agentType": "Explore", "toolUseId": "toolu_1"});
    let said = [line(&demo, &json!("from the subagent"))];
    claude.subagent("demo", S1, "a1", &meta, &said);
    let other = temp.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let other = real_path(&other).unwrap();
    for session in [S2, S3] {
        let _ = claude.transcript("other", session, &[line(&other, &json!("elsewhere"))]);
    }
}

/// A user skill, a user command, the plugin `p@m` with a skill, the plugin `bad@m` with a broken
/// manifest, and the skills `tidy` and `big` of the demo project.
fn extensions_of(claude: &ClaudeFixture, temp: &TempDir) {
    let root = real_path(claude.root()).unwrap();
    let cache = root.join("plugins/cache/m");
    let installed = json!({"version": 2, "plugins": {
        "p@m": [{"scope": "user", "version": "1", "installPath": cache.join("p")}],
        "bad@m": [{"scope": "user", "version": "1", "installPath": cache.join("bad")}],
    }});
    claude.raw(
        "plugins/installed_plugins.json",
        installed.to_string().as_bytes(),
    );
    claude.raw(
        "plugins/cache/m/p/.claude-plugin/plugin.json",
        br#"{"name": "p", "version": "1"}"#,
    );
    claude.raw(
        "plugins/cache/m/bad/.claude-plugin/plugin.json",
        b"not json",
    );
    claude.raw(
        "plugins/cache/m/p/skills/brought/SKILL.md",
        b"---\ndescription: Brought\n---\n",
    );
    claude.raw(
        "skills/mine/SKILL.md",
        b"---\ndescription: Mine\n---\nbody\n",
    );
    claude.raw("commands/hello.md", b"Say hello\n");
    let skills = demo(temp).join(".claude/skills");
    write(&skills.join("tidy/SKILL.md"), SKILL.as_bytes());
    let big = format!("---\ndescription: Big\n---\n{}", "a".repeat(70_000));
    write(&skills.join("big/SKILL.md"), big.as_bytes());
}

/// Claude's folder and the host's temp folder with all of the above.
fn folders() -> (ClaudeFixture, TempDir) {
    let claude = ClaudeFixture::new();
    let temp = TempDir::new().unwrap();
    sessions_of(&claude, &temp);
    extensions_of(&claude, &temp);
    (claude, temp)
}

/// A running host over [`folders`], with the report of S1 among nika's own, and a connection of
/// the app.
fn running(clients: Vec<PeerFacts>) -> (Host, Wire) {
    let (claude, temp) = folders();
    let host = Host::start_over(claude, temp, clients, |_| {});
    let app = host.app();
    // After the hello: the host has made its state folder private by then.
    let reports: PathBuf = temp_config(&host.temp)
        .paths
        .state
        .join("projects")
        .join(host.project.as_str())
        .join("reports");
    write(&reports.join("demo.session"), S1.as_bytes());
    write(&reports.join("demo.md"), b"# Report\nSTATUS: DONE\n");
    (host, app)
}

/// The reading of a host over temp folders, with `claude` as Claude's folder.
fn reading_over(temp: &TempDir, claude: Option<PathBuf>) -> Option<Reading> {
    // The folder of the views is a temp one in every case: without one they would read the
    // real folder.
    let config = temp_config(temp);
    let (owner, log) = open_folders(&config.paths).unwrap();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let (projects, settings) =
        config_features(&config.paths, owner.clone(), Arc::clone(&clock), &log);
    let sessions = Arc::new(Sessions::new());
    let views = views(
        &config, &sessions, &projects, &settings, &clock, &owner, &log,
    );
    reading(ReadingPorts {
        paths: config.paths.clone(),
        owner,
        claude: claude.map(ClaudeDir::at),
        views: &views,
        projects,
        settings,
        clock,
        log,
    })
}

fn table_of(reading: Option<&Reading>) -> OpTable {
    let extras = Extras {
        reading,
        ..Extras::default()
    };
    op_table(&Arc::new(Sessions::new()), PROTO, extras)
}

#[test]
fn pos_every_op_of_this_part_has_a_handler() {
    let temp = TempDir::new().unwrap();
    let reading = reading_over(&temp, Some(temp.path().join("claude")));

    let table = table_of(reading.as_ref());

    for op in OPS {
        assert!(table.ops().contains(&op), "{}", op.as_str());
    }
}

#[test]
fn neg_a_host_without_claudes_folder_has_none_of_the_ops() {
    let temp = TempDir::new().unwrap();
    let reading = reading_over(&temp, None);

    assert!(reading.is_none());
    let table = table_of(reading.as_ref());

    for op in OPS {
        assert!(table.get(op).is_none(), "{}", op.as_str());
    }
}

fn entries(page: &Value) -> &Vec<Value> {
    page["entries"].as_array().unwrap()
}

/// The pages of S1 from the newest back to the start.
fn pages_of_s1(app: &mut Wire) -> Vec<Value> {
    let mut pages: Vec<Value> = Vec::new();
    let mut args = json!({"session": S1});
    loop {
        let page = app.call(OpName::HistoryPage, args.clone()).unwrap();
        let before = page["next_before"].clone();
        pages.push(page);
        if before.is_null() {
            return pages;
        }
        args["before"] = before;
        assert!(pages.len() < LINES, "the pages do not end");
    }
}

#[test]
fn pos_history_pages_of_a_synthetic_transcript() {
    let (host, mut app) = running(vec![app_facts()]);

    let pages = pages_of_s1(&mut app);

    let held: Vec<usize> = pages.iter().map(|page| entries(page).len()).collect();
    assert_eq!(held, [50, 50, 20]);
    let oldest_first: Vec<&Value> = pages.iter().rev().flat_map(entries).collect();
    assert_eq!(oldest_first.len(), LINES);
    assert_eq!(oldest_first[0]["text"], "m0");
    let call = oldest_first[CALL_LINE];
    assert_eq!(
        (&call["tool"], &call["subagent"]),
        (&json!("Agent"), &json!("a1"))
    );

    let sub = json!({"session": S1, "agent": "a1"});
    let sub = app.call(OpName::SubagentPage, sub).unwrap();
    assert_eq!(entries(&sub)[0]["text"], "from the subagent");

    let report = app.call(OpName::ReportGet, json!({"session": S1})).unwrap();
    assert_eq!(report["name"], "demo");
    assert_eq!(report["text"], "# Report\nSTATUS: DONE");

    let shot = oldest_first[PICTURE_LINE];
    assert_eq!(shot["kind"], "image");
    let mut joined = Vec::new();
    for offset in [0, 196_608] {
        let args = json!({"session": S1, "ref": shot["id"], "offset": offset});
        let piece = app.call(OpName::ImageGet, args).unwrap();
        assert_eq!(piece["size"], PICTURE_LEN);
        joined.extend(decode(piece["data"].as_str().unwrap()).unwrap());
    }
    assert_eq!(joined, picture());
    host.stop(app);
}

#[test]
fn pos_a_skill_is_edited_and_switched_off() {
    let (host, mut app) = running(vec![app_facts()]);
    let project = host.project.clone();

    let list = app.call(OpName::SkillsList, json!({"project": project}));
    let list = list.unwrap();
    let names = list["skills"].as_array().unwrap().iter();
    assert!(names.map(|row| &row["name"]).any(|name| name == "tidy"));

    let edit = json!({"project": project, "name": "tidy", "text": EDITED});
    let preview = app.call(OpName::SkillsPreview, edit.clone()).unwrap();
    assert_eq!(preview["changed"], true);
    let mut apply = edit;
    apply["hash"] = preview["hash"].clone();
    let applied = app.call(OpName::SkillsApply, apply).unwrap();
    assert_eq!(applied["written"], json!([".claude/skills/tidy/SKILL.md"]));
    let file = demo(&host.temp).join(".claude/skills/tidy/SKILL.md");
    assert_eq!(fs::read_to_string(file).unwrap(), EDITED);

    let set = json!({"scope": project, "kind": "skill", "name": "tidy", "state": "off"});
    app.call(OpName::ItemSet, set).unwrap();
    let list = app.call(OpName::SkillsList, json!({"project": project}));
    let effective = list.unwrap()["states"]["effective"]["skills"]["tidy"].clone();
    assert_eq!(effective, json!({"state": "off", "from": "project"}));
    host.stop(app);
}

/// The key of the group of `snapshot` that holds `session`.
fn group_of(snapshot: &Value, session: &str) -> Option<Value> {
    let groups = snapshot["groups"].as_array().unwrap();
    let holds = |group: &&Value| {
        let rows = group["sessions"].as_array().unwrap();
        rows.iter().any(|row| row["session"] == session)
    };
    groups.iter().find(holds).map(|group| group["key"].clone())
}

#[test]
fn pos_a_removed_folder_leaves_the_agents_event() {
    let (host, mut app) = running(vec![app_facts()]);
    app.subscribe();
    let first = app.event(EVENT_WAIT).unwrap();
    let group = group_of(&first.data, S2).unwrap();

    let removed = app.call(OpName::GroupRemove, json!({"group": group}));

    assert_eq!(removed.unwrap()["sessions"], 2);
    let next = app.event(EVENT_WAIT).unwrap();
    let groups = next.data["groups"].as_array().unwrap();
    assert!(groups.iter().all(|one| one["key"] != group));
    assert!(group_of(&next.data, S1).is_some());
    host.stop(app);
}
