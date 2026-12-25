//! `nika projects` as a process: what it adds, lists and removes through a real host, and what it
//! refuses. Every host runs in its own temp folder (see `common`).

#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
mod common;
#[allow(dead_code, reason = "each test crate uses its own part of the helpers")]
#[path = "common/project.rs"]
mod project;

use std::fs;
use std::path::Path;

use common::{HostProcess, Sandbox, TestResult};
use nika_platform::paths::{project_key_for, real_path};
use project::{Ran, project, run_in, spawn, spawned_id};
use serde_json::{Value, from_str, json};

/// The one line of a usage error.
const USAGE_LINE: &str = "nika: usage: nika <status [--json] | spawn <name> <model> <brief> | \
                          attach <name> | projects <list [--json] | add <dir> | remove <key>> | \
                          help | --version>\n";

fn host(sandbox: &Sandbox) -> TestResult<HostProcess> {
    let mut host = sandbox.host("{}")?;
    sandbox.wait_for(&mut host)?;
    Ok(host)
}

/// `nika projects` with `args`, run in `folder`.
fn projects(sandbox: &Sandbox, folder: &Path, args: &[&str]) -> TestResult<Ran> {
    let args = [&["projects"], args].concat();
    run_in(sandbox.nika(&args), folder, b"")
}

/// The one line a command that did its work printed.
fn said(ran: &Ran) -> &str {
    assert_eq!(ran.code, Some(0), "{ran:?}");
    assert_eq!(ran.stderr, "", "{ran:?}");
    ran.stdout.strip_suffix('\n').unwrap_or(&ran.stdout)
}

/// Fails unless the command ended with `code`, printed nothing and said one line, which is
/// returned.
fn refused(ran: &Ran, code: i32) -> &str {
    assert_eq!(ran.code, Some(code), "{ran:?}");
    assert_eq!(ran.stdout, "", "{ran:?}");
    assert_eq!(ran.stderr.lines().count(), 1, "{ran:?}");
    assert!(ran.stderr.starts_with("nika: "), "{ran:?}");
    &ran.stderr
}

#[test]
fn pos_projects_add_list_remove() -> TestResult {
    let sandbox = Sandbox::new()?;
    let _host = host(&sandbox)?;
    let root = sandbox.root();
    let folder = root.join("demo");
    fs::create_dir(&folder)?;
    let real = real_path(&folder)?;
    let key = project_key_for(&real)?;
    let key = key.as_str();
    let given = folder.to_str().ok_or("not text")?;

    let added = projects(&sandbox, &root, &["add", given])?;
    assert_eq!(said(&added), format!("added {key} demo"));
    let again = projects(&sandbox, &root, &["add", given])?;
    assert_eq!(said(&again), format!("already added {key} demo"));
    let listed = projects(&sandbox, &root, &["list"])?;
    assert_eq!(said(&listed), format!("{key}  demo  {}", real.display()));
    let as_json = projects(&sandbox, &root, &["list", "--json"])?;
    assert_eq!(
        from_str::<Value>(said(&as_json))?,
        json!({
            "projects": [{"key": key, "name": "demo", "dir": real}],
            "warnings": [],
            "notices": [],
        })
    );
    let removed = projects(&sandbox, &root, &["remove", key])?;
    assert_eq!(said(&removed), format!("removed {key}"));
    assert_eq!(projects(&sandbox, &root, &["list"])?.stdout, "");
    assert!(folder.is_dir(), "the folder is not touched");
    Ok(())
}

#[test]
fn pos_projects_add_of_a_relative_dir_resolves_against_the_current_folder() -> TestResult {
    let sandbox = Sandbox::new()?;
    let _host = host(&sandbox)?;
    let root = sandbox.root();
    fs::create_dir(root.join("demo"))?;
    let key = project_key_for(&real_path(&root.join("demo"))?)?;

    let added = projects(&sandbox, &root, &["add", "demo"])?;

    assert_eq!(said(&added), format!("added {} demo", key.as_str()));
    Ok(())
}

#[test]
fn neg_projects_usage_exits_2() -> TestResult {
    let sandbox = Sandbox::new()?;

    for args in [
        &[][..],
        &["add"],
        &["add", "a", "b"],
        &["remove"],
        &["list", "-x"],
        &["zap"],
    ] {
        let ran = projects(&sandbox, &sandbox.root(), args)?;

        assert_eq!(ran.code, Some(2), "{ran:?}");
        assert_eq!(ran.stdout, "", "{ran:?}");
        assert_eq!(ran.stderr, USAGE_LINE, "{args:?}");
    }
    assert!(!sandbox.state_dir().exists(), "nothing was started");
    Ok(())
}

#[cfg(unix)]
#[test]
fn neg_projects_add_of_a_folder_that_is_not_utf8_exits_2_and_sends_nothing() -> TestResult {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let sandbox = Sandbox::new()?;
    let mut command = sandbox.nika(&["projects", "add"]);
    command.arg(OsStr::from_bytes(b"demo\xff"));

    let ran = run_in(command, &sandbox.root(), b"")?;

    refused(&ran, 2);
    // Refused before the command looks for a host.
    assert!(!sandbox.state_dir().exists(), "nothing was started");
    Ok(())
}

#[test]
fn neg_projects_add_of_a_file_or_a_missing_folder_exits_3() -> TestResult {
    let sandbox = Sandbox::new()?;
    let _host = host(&sandbox)?;
    let root = sandbox.root();
    fs::write(root.join("f.txt"), "x")?;

    let file = projects(&sandbox, &root, &["add", "f.txt"])?;
    assert!(refused(&file, 3).contains("must be a folder"), "{file:?}");
    let missing = projects(&sandbox, &root, &["add", "missing"])?;
    assert!(refused(&missing, 3).contains("not found"), "{missing:?}");

    assert_eq!(projects(&sandbox, &root, &["list"])?.stdout, "");
    Ok(())
}

#[test]
fn neg_projects_remove_of_an_unlisted_or_bad_key_exits_3() -> TestResult {
    let sandbox = Sandbox::new()?;
    let _host = host(&sandbox)?;

    for key in ["1111111111111111", "no-such-key"] {
        let ran = projects(&sandbox, &sandbox.root(), &["remove", key])?;

        let said = refused(&ran, 3);
        assert!(said.contains("nika projects list"), "{key}: {said}");
    }
    Ok(())
}

#[test]
fn pos_spawn_finds_a_project_added_with_nika_projects_add() -> TestResult {
    let sandbox = Sandbox::new()?;
    // No seeds: the host learns the project from `config.json`.
    let _host = host(&sandbox)?;
    let (folder, _) = project(&sandbox, "demo")?;
    let given = folder.to_str().ok_or("not text")?;
    said(&projects(&sandbox, &sandbox.root(), &["add", given])?);

    let ran = spawn(&sandbox, &folder, "demo", "say hello")?;

    spawned_id(&ran, "demo")?;
    Ok(())
}

#[test]
fn neg_spawn_in_a_removed_project_is_not_found() -> TestResult {
    let sandbox = Sandbox::new()?;
    let _host = host(&sandbox)?;
    let (folder, key) = project(&sandbox, "demo")?;
    let given = folder.to_str().ok_or("not text")?;
    said(&projects(&sandbox, &sandbox.root(), &["add", given])?);
    said(&projects(&sandbox, &sandbox.root(), &["remove", &key])?);

    let ran = spawn(&sandbox, &folder, "demo", "say hello")?;

    assert!(refused(&ran, 3).contains("not found"), "{ran:?}");
    Ok(())
}

/// Writes `text` as the sandbox's `config.json`, before a host reads it.
fn write_config(sandbox: &Sandbox, text: &str) -> TestResult {
    // `NIKA_CONFIG_DIR` of the sandbox is the base; nika's folder is below it.
    let dir = sandbox.root().join("c").join("nika");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("config.json"), text)?;
    Ok(())
}

#[test]
fn neg_projects_list_over_a_garbage_config_says_so() -> TestResult {
    let sandbox = Sandbox::new()?;
    write_config(&sandbox, "{\"projects\": [")?;
    let _host = host(&sandbox)?;

    let ran = projects(&sandbox, &sandbox.root(), &["list"])?;

    assert_eq!(ran.code, Some(0), "{ran:?}");
    assert_eq!(ran.stdout, "", "{ran:?}");
    assert_eq!(ran.stderr.lines().count(), 1, "{ran:?}");
    assert!(
        ran.stderr
            .starts_with("nika: config.json is not a JSON object"),
        "{ran:?}"
    );
    Ok(())
}

#[test]
fn pos_projects_list_after_a_migration_says_what_was_lost() -> TestResult {
    const WARNING: &str = "limits.maxAgents: must be an integer from 1 to 8; default used";
    const CARRIED: &str = "Your nika 0.x settings were carried over. Fit and pane placement no \
                           longer exist and were removed.";
    const LOSS: &str = "Some nika 0.x settings could not be carried over; the warnings name \
                        them. The old file is kept in the migration folder of nika's state folder.";

    let sandbox = Sandbox::new()?;
    write_config(&sandbox, r#"{"limits": {"maxAgents": 9}, "fit": {}}"#)?;
    let _host = host(&sandbox)?;

    let listed = projects(&sandbox, &sandbox.root(), &["list"])?;
    let as_json = projects(&sandbox, &sandbox.root(), &["list", "--json"])?;

    assert_eq!(listed.code, Some(0), "{listed:?}");
    assert_eq!(listed.stdout, "", "{listed:?}");
    assert_eq!(
        listed.stderr,
        format!("nika: {WARNING}\nnika: {CARRIED}\nnika: {LOSS}\n")
    );
    assert_eq!(
        from_str::<Value>(said(&as_json))?,
        json!({"projects": [], "warnings": [WARNING], "notices": [CARRIED, LOSS]})
    );
    Ok(())
}

#[test]
fn pos_help_lists_projects() -> TestResult {
    let sandbox = Sandbox::new()?;

    let help = run_in(sandbox.nika(&["help"]), &sandbox.root(), b"")?;

    assert!(help.stdout.contains("nika projects list"), "{help:?}");
    Ok(())
}
