//! Who gets none of the ops, what no op writes and what no refusal says.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::path::Path;
use std::time::{Instant, SystemTime};

use nika_claude::testing::{S1, S2};
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ops::OpName;
use nika_kernel::proto::ClientKind;
use nika_platform::paths::real_path;
use serde_json::{Value, json};

use super::{EDITED, OPS, PICTURE_LINE, folders, running};
use crate::compose::index_tests::{EVENT_WAIT, Host, Wire, agent_facts, app_facts, user_facts};
use crate::compose::tests::temp_config;

#[test]
fn neg_an_agent_the_command_line_and_a_hook_get_none_of_it() {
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
        for op in OPS {
            let answer = wire.call(op, json!({}));
            assert_eq!(answer, Err(ErrorCode::Forbidden), "{who} {}", op.as_str());
        }
    }
    host.stop(app);
}

/// `root` and every file and folder below it, with its size, its mode and the time it was last
/// written. The root's own time shows a file that was made there and removed again.
fn listing(root: &Path) -> BTreeMap<OsString, (u64, Permissions, SystemTime)> {
    let meta = fs::symlink_metadata(root).unwrap();
    let seen = (meta.len(), meta.permissions(), meta.modified().unwrap());
    let mut found = BTreeMap::from([(root.as_os_str().to_owned(), seen)]);
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                folders.push(path.clone());
            }
            let seen = (meta.len(), meta.permissions(), meta.modified().unwrap());
            found.insert(path.into_os_string(), seen);
        }
    }
    found
}

/// Sends one request that has to work, and keeps the op it was.
fn works(app: &mut Wire, called: &mut BTreeSet<&'static str>, op: OpName, args: Value) -> Value {
    called.insert(op.as_str());
    app.answer(op, args)
        .unwrap_or_else(|error| panic!("{}: {error:?}", op.as_str()))
}

#[test]
fn neg_claudes_folder_is_never_written() {
    let (claude, temp) = folders();
    let root = claude.root().to_path_buf();
    let before = listing(&root);
    let host = Host::start_over(claude, temp, vec![app_facts()], |_| {});
    let mut app = host.app();
    let reports = temp_config(&host.temp).paths.state.join("projects");
    let reports = reports.join(host.project.as_str()).join("reports");
    fs::create_dir_all(&reports).unwrap();
    fs::write(reports.join("demo.session"), S1).unwrap();
    fs::write(reports.join("demo.md"), "STATUS: DONE\n").unwrap();
    let project = json!(host.project);
    let mut called = BTreeSet::new();
    let mut ok = |app: &mut Wire, op, args| works(app, &mut called, op, args);

    let of_project = json!({"project": project});
    ok(&mut app, OpName::CommandsList, of_project.clone());
    let page = ok(
        &mut app,
        OpName::HistoryPage,
        json!({"session": S1, "limit": 200}),
    );
    let shot = page["entries"][PICTURE_LINE]["id"].clone();
    ok(
        &mut app,
        OpName::SubagentPage,
        json!({"session": S1, "agent": "a1"}),
    );
    ok(
        &mut app,
        OpName::ImageGet,
        json!({"session": S1, "ref": shot}),
    );
    ok(&mut app, OpName::ReportGet, json!({"session": S1}));
    let of_week = json!({"period": "7d", "group": "project"});
    ok(&mut app, OpName::UsageSummary, of_week);
    wait_for_the_refresh(&host);
    ok(&mut app, OpName::PluginsList, of_project.clone());
    let info = json!({"name": "p@m", "project": project});
    ok(&mut app, OpName::PluginsInfo, info);
    ok(&mut app, OpName::SkillsList, of_project);
    ok(&mut app, OpName::SkillsInfo, json!({"name": "mine"}));
    let off = json!({"scope": "settings", "kind": "skill", "name": "mine", "state": "off"});
    ok(&mut app, OpName::ItemSet, off);
    let mut edit = json!({"project": project, "name": "tidy", "text": EDITED});
    let preview = ok(&mut app, OpName::SkillsPreview, edit.clone());
    edit["hash"] = preview["hash"].clone();
    ok(&mut app, OpName::SkillsApply, edit);
    ok(&mut app, OpName::SessionRemove, json!({"session": S2}));
    ok(&mut app, OpName::HiddenList, json!({}));
    ok(&mut app, OpName::SessionUnhide, json!({"session": S2}));
    let snapshot = ok_snapshot(&mut app);
    let group = super::group_of(&snapshot, S2).unwrap();
    ok(&mut app, OpName::GroupRemove, json!({"group": group}));
    ok(&mut app, OpName::GroupUnhide, json!({"group": group}));

    let expected: BTreeSet<&str> = OPS.iter().map(|op| op.as_str()).collect();
    assert_eq!(called, expected);
    // Before the stop, which removes the synthetic folder with the host.
    assert_eq!(listing(&root), before);
    host.stop(app);
}

/// Waits until the refresh that `usage.summary` starts has saved the ledger of the project, its
/// one group with a transcript, so that all it reads of Claude's folder is seen after it. The
/// file is watched: a request a turn would meet the host's rate limit.
fn wait_for_the_refresh(host: &Host) {
    let ledger = format!("{}.json", host.project.as_str());
    let ledger = temp_config(&host.temp).paths.usage_dir().join(ledger);
    let start = Instant::now();
    while !ledger.exists() {
        assert!(start.elapsed() < EVENT_WAIT, "no ledger was saved");
        std::thread::yield_now();
    }
}

/// The list of sessions, which is no op of this part.
fn ok_snapshot(app: &mut Wire) -> Value {
    app.call(OpName::SnapshotGet, json!({})).unwrap()
}

/// One refusal of each op of this part, and a few more where an error of the files is behind it.
fn refused(project: &Value) -> Vec<(OpName, Value)> {
    let unlisted = "0123456789abcdef";
    let edit = |name: &str, text: &str| json!({"project": project, "name": name, "text": text});
    let mut stale = edit("tidy", EDITED);
    stale["hash"] = json!("0".repeat(64));
    vec![
        (OpName::CommandsList, json!({"project": unlisted})),
        (OpName::HistoryPage, json!({"session": "../projects/x"})),
        (OpName::HistoryPage, json!({"session": S1, "limit": 0})),
        (OpName::SubagentPage, json!({"session": S1, "agent": "a9"})),
        (OpName::ImageGet, json!({"session": S1, "ref": "0:0"})),
        (OpName::ReportGet, json!({"session": S2})),
        (
            OpName::UsageSummary,
            json!({"period": "1d", "group": "project"}),
        ),
        (OpName::PluginsList, json!({"project": unlisted})),
        (OpName::PluginsInfo, json!({"name": "bad@m"})),
        (OpName::PluginsInfo, json!({"name": "none@m"})),
        (OpName::SkillsList, json!({"project": unlisted})),
        (OpName::SkillsInfo, json!({"name": "nope"})),
        (
            OpName::ItemSet,
            json!({"scope": "settings", "kind": "plugin", "name": "none@m", "state": "on"}),
        ),
        (OpName::SkillsPreview, edit("tidy", "no header")),
        (OpName::SkillsPreview, edit("big", EDITED)),
        (OpName::SkillsPreview, edit("nope", EDITED)),
        (OpName::SkillsApply, stale),
        (OpName::HiddenList, json!({"x": 1})),
        (OpName::SessionRemove, json!({"session": "nope"})),
        (OpName::SessionUnhide, json!({"session": "nope"})),
        (OpName::GroupRemove, json!({"group": project})),
        (OpName::GroupRemove, json!({"group": unlisted})),
        (OpName::GroupUnhide, json!({"group": "general"})),
    ]
}

#[test]
fn neg_no_error_holds_a_path() {
    let (host, mut app) = running(vec![app_facts(), agent_facts()]);
    host.run_agent(1, S1);
    let paths = temp_config(&host.temp).paths;
    let mut agent = Wire::open(&host.endpoint, ClientKind::Cli, true);
    let project = json!(host.project);
    let mut errors: Vec<(OpName, ErrorBody)> = Vec::new();

    for (op, args) in refused(&project) {
        let error = app.answer(op, args.clone()).expect_err(op.as_str());
        errors.push((op, error));
    }
    // A removed list that is a folder can be neither read nor written.
    fs::create_dir_all(paths.hidden_file()).unwrap();
    let remove = json!({"session": S2});
    let error = app.answer(OpName::SessionRemove, remove).unwrap_err();
    errors.push((OpName::SessionRemove, error));
    let error = agent.answer(OpName::HistoryPage, json!({})).unwrap_err();
    errors.push((OpName::HistoryPage, error));

    let ops: BTreeSet<&str> = errors.iter().map(|(op, _)| op.as_str()).collect();
    assert_eq!(ops.len(), OPS.len());
    let temps = [
        host.temp.path().to_path_buf(),
        host.claude.root().to_path_buf(),
    ];
    // A temp folder's own name is in every spelling of a path below it.
    let mut names = Vec::new();
    for temp in temps {
        for spelling in [temp.clone(), real_path(&temp).unwrap()] {
            let name = spelling.file_name().unwrap().to_str().unwrap().to_owned();
            names.push(name);
        }
    }
    let holds = |text: &str, forms: &[&str]| {
        let temp = names.iter().any(|name| text.contains(name.as_str()));
        temp || forms.iter().any(|form| text.contains(form))
    };
    // A path relative to Claude's folder holds no temp folder's name. An answer is JSON, which
    // writes a Windows separator twice. A log line is plain text, and a constant text in it has
    // each separator written as `_` (`shared::log`).
    let in_an_answer = ["projects/", r"projects\\"];
    let in_the_log = ["projects/", r"projects\", "projects_"];
    for (op, error) in &errors {
        let sent = serde_json::to_string(error).unwrap();
        assert!(!holds(&sent, &in_an_answer), "{}: {sent}", op.as_str());
    }
    // Each line is written before the answer it belongs to; the stop removes the folder.
    let log = fs::read_to_string(paths.state.join("logs").join("host.log")).unwrap();
    assert!(log.contains("forbidden"), "{log}");
    assert!(log.contains("hidden_ignored"), "{log}");
    assert!(!holds(&log, &in_the_log), "{log}");
    host.stop(app);
}
