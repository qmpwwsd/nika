//! Tests of `skills.list` and `skills.info`.
//! The proofs that the longest answers fit a frame are in `frames`.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use nika_claude::dirs::ClaudeDir;
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ops::OpName;
use nika_kernel::view::{SkillReason, SkillRow, SkillSource};
use nika_platform::user::current_owner;
use serde_json::{Value, json};

use super::{Setup, UNLISTED, call, error, longest_states, not_found};
use crate::features::extensions::domain::{Library, SkillEntry};
use crate::features::extensions::infra::claude::ClaudeLibrary;
use crate::features::extensions::infra::fake::FakeLibrary;

mod frames;
mod text;

/// The most bytes of a text nika reads.
const TEXT_BYTES: usize = 65_536;

fn put(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn user_skill(setup: &Setup, folder: &str, text: &str) {
    let path = setup.claude().join("skills").join(folder);
    put(&path.join("SKILL.md"), text.as_bytes());
}

fn project_skill(root: &Path, folder: &str, bytes: &[u8]) {
    let path = root.join(".claude/skills").join(folder);
    put(&path.join("SKILL.md"), bytes);
}

/// Lists the plugin `p@m` with one skill, `brought`.
fn plugin_skill(setup: &Setup) {
    let folder = setup.plugin("p@m", "{}");
    let text = "---\ndescription: brought\n---\n";
    put(&folder.join("skills/brought/SKILL.md"), text.as_bytes());
}

fn info(setup: &Setup, args: Value) -> Result<Value, ErrorBody> {
    call(&setup.real_table(), OpName::SkillsInfo, args)
}

fn invalid(field: &str, why: &str) -> ErrorBody {
    let detail = json!({"field": field, "why": why});
    error(ErrorCode::Invalid, None, Some(detail))
}

fn library(setup: &Setup) -> ClaudeLibrary {
    ClaudeLibrary::new(ClaudeDir::at(setup.claude()), current_owner().unwrap())
}

#[test]
fn pos_the_list_holds_the_rows_and_the_states() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    setup.states(
        &key,
        &json!({"skills": {"mine": "off"}}),
        &json!({"skills": {"theirs": "name-only"}}),
    );
    user_skill(&setup, "mine", "---\nname: my-name\n---\n");
    project_skill(&root, "theirs", b"---\ndescription: here\n---\n");
    let table = setup.real_table();

    let answer = call(&table, OpName::SkillsList, json!({"project": key})).unwrap();

    let mine = json!({
        "name": "mine", "menu_name": "my-name", "settable": true, "sources": ["user"],
        "plugin": null, "description": null, "user_invocable": true, "model_invocable": true,
    });
    let theirs = json!({
        "name": "theirs", "menu_name": null, "settable": true, "sources": ["project"],
        "plugin": null, "description": "here", "user_invocable": true, "model_invocable": true,
    });
    assert_eq!(answer["skills"], json!([mine, theirs]));
    assert_eq!(
        answer["states"]["effective"]["skills"],
        json!({
            "mine": {"state": "off", "from": "settings"},
            "theirs": {"state": "name-only", "from": "project"},
        })
    );

    let answer = call(&table, OpName::SkillsList, json!({})).unwrap();
    assert_eq!(answer["skills"], json!([mine]));
    assert_eq!(answer["states"]["own"], json!(null));
}

#[test]
fn neg_a_project_whose_folder_is_gone_has_no_skills_of_its_own() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    user_skill(&setup, "mine", "");
    project_skill(&root, "theirs", b"");
    fs::remove_dir_all(&root).unwrap();

    let answer = call(
        &setup.real_table(),
        OpName::SkillsList,
        json!({"project": key}),
    )
    .unwrap();

    let skills = answer["skills"].as_array().unwrap();
    assert_eq!((skills.len(), &skills[0]["name"]), (1, &json!("mine")));

    // The reader itself, asked for a folder it cannot open.
    let entries = library(&setup).skills(Some(&root));
    let names: Vec<_> = entries.iter().map(|e| e.row.name.as_str()).collect();
    assert_eq!(names, ["mine"]);
}

#[test]
fn pos_a_project_skill_has_its_body_unchanged() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    let text = "---\r\ndescription: here\r\n---\r\n\tbody  \u{feff}\r\n\r\n";
    user_skill(&setup, "both", "---\ndescription: mine\n---\n");
    project_skill(&root, "both", text.as_bytes());

    let answer = info(&setup, json!({"name": "both", "project": key})).unwrap();

    assert_eq!(
        answer,
        json!({
            "name": "both", "sources": ["user", "project"], "plugin": null,
            "headers": [
                {"source": "user", "fields": {"description": "mine"}},
                {"source": "project", "fields": {"description": "here"}},
            ],
            "body": text, "editable": true, "reason": null,
        })
    );

    let longest = "a".repeat(TEXT_BYTES);
    project_skill(&root, "long", longest.as_bytes());
    let answer = info(&setup, json!({"name": "long", "project": key})).unwrap();
    assert_eq!(answer["editable"], json!(true));
    assert_eq!(answer["body"], json!(longest));
}

#[test]
fn neg_a_body_nika_cannot_keep_is_named_not_sent() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    let large = vec![b'a'; TEXT_BYTES + 1];
    let large_bytes = vec![0xff; TEXT_BYTES + 1];
    let cases: [(&str, &[u8], &str); 7] = [
        // The size is judged before the bytes are read as text.
        ("both", &large_bytes, "too-large"),
        ("mixed", b"a\r\nb\n", "mixed-line-ends"),
        ("hidden", "a\u{200b}\n".as_bytes(), "control-character"),
        ("bytes", b"a\xff\n", "not-utf8"),
        ("large", &large, "too-large"),
        // Of several faults the first of 0.x is named.
        ("all", b"\xff\x01\r\nb\n", "not-utf8"),
        ("two", b"\x01\r\nb\n", "mixed-line-ends"),
    ];
    for (folder, bytes, reason) in cases {
        project_skill(&root, folder, bytes);

        let answer = info(&setup, json!({"name": folder, "project": key})).unwrap();

        let got = (&answer["body"], &answer["editable"], &answer["reason"]);
        assert_eq!(
            got,
            (&json!(null), &json!(false), &json!(reason)),
            "{folder}"
        );
    }

    // Gone between the listing and the read.
    assert_eq!(
        library(&setup).skill_text(&root, "gone"),
        Err(SkillReason::Missing)
    );
    assert_eq!(
        library(&setup).skill_text(&root.join("gone"), "mixed"),
        Err(SkillReason::Missing)
    );
    let entry = entry("gone", SkillSource::Project, Some("gone"));
    let fake = FakeLibrary::with_skills(vec![entry], Err(SkillReason::Missing));
    let table = setup.table_of(Arc::new(fake));
    let args = json!({"name": "gone", "project": key});
    let answer = call(&table, OpName::SkillsInfo, args).unwrap();
    assert_eq!(answer["reason"], json!("missing"));
}

#[test]
fn neg_a_text_that_may_not_be_read_is_refused() {
    let setup = Setup::new();
    let (_, root) = setup.project();
    project_skill(&root, "twice", b"text");
    let file = root.join(".claude/skills/twice/SKILL.md");
    fs::hard_link(&file, root.join("second")).unwrap();
    fs::create_dir_all(root.join(".claude/skills/folder/SKILL.md")).unwrap();

    for folder in ["twice", "folder", "..", "a b"] {
        assert_eq!(
            library(&setup).skill_text(&root, folder),
            Err(SkillReason::Refused),
            "{folder}"
        );
    }
}

#[test]
fn neg_user_and_plugin_skills_have_no_body() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    user_skill(&setup, "mine", "---\ndescription: m\n---\ntext\n");
    plugin_skill(&setup);

    for (args, sources, plugin) in [
        (json!({"name": "mine", "project": key}), "user", json!(null)),
        (
            json!({"name": "brought", "plugin": "p@m"}),
            "plugin",
            json!("p@m"),
        ),
    ] {
        let answer = info(&setup, args).unwrap();

        assert_eq!(answer["sources"], json!([sources]));
        assert_eq!(answer["plugin"], plugin);
        assert_eq!(answer["headers"].as_array().unwrap().len(), 1);
        for key in ["body", "editable", "reason"] {
            assert_eq!(answer[key], json!(null), "{key}");
        }
    }
}

#[test]
fn neg_skill_names_and_projects_are_checked() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    project_skill(&root, "theirs", b"");
    plugin_skill(&setup);
    let bad_name = invalid("name", "must be a skill name");

    for args in [
        json!({"name": "a b"}),
        json!({"name": ".."}),
        json!({"name": "p:brought"}),
        json!({"name": 5}),
        json!({"name": "a b", "plugin": "p@m"}),
    ] {
        assert_eq!(info(&setup, args.clone()), Err(bad_name.clone()), "{args}");
    }
    for plugin in [json!("p"), json!("../x@m"), json!(5)] {
        let answer = info(&setup, json!({"name": "brought", "plugin": plugin}));
        let why = invalid("plugin", "must be <plugin>@<marketplace>");
        assert_eq!(answer, Err(why), "{plugin}");
    }
    for args in [
        json!({"name": "unknown", "project": key}),
        // A project's skill without its project, and a plugin's without its plugin.
        json!({"name": "theirs"}),
        json!({"name": "brought"}),
        json!({"name": "brought", "plugin": "other@m"}),
        json!({"name": "theirs", "plugin": "p@m", "project": key}),
        json!({"name": "theirs", "project": UNLISTED}),
    ] {
        assert_eq!(info(&setup, args.clone()), Err(not_found()), "{args}");
    }
    let table = setup.real_table();
    let answer = call(&table, OpName::SkillsList, json!({"project": UNLISTED}));
    assert_eq!(answer, Err(not_found()));
    for (op, args) in [
        (OpName::SkillsList, json!([])),
        (OpName::SkillsList, json!({"project": "../x"})),
        (OpName::SkillsList, json!({"path": "x"})),
        (OpName::SkillsInfo, json!({})),
        (OpName::SkillsInfo, json!({"name": "theirs", "path": "x"})),
    ] {
        let answer = call(&table, op, args.clone()).map_err(|e| e.code);
        assert_eq!(answer, Err(ErrorCode::Invalid), "{args}");
    }
}

#[test]
fn neg_a_shown_name_never_reaches_a_folder_that_cannot_be_set() {
    let setup = Setup::new();
    let (key, _) = setup.project();
    // It is shown as `a`, which passes the check of a name.
    let mut shown = entry("a", SkillSource::Project, None);
    shown.row.settable = false;
    let fake = Arc::new(FakeLibrary::with_skills(vec![shown], Ok(String::new())));
    let table = setup.table_of(fake.clone());

    let answer = call(
        &table,
        OpName::SkillsInfo,
        json!({"name": "a", "project": key}),
    );

    assert_eq!(answer, Err(not_found()));
    assert_eq!(fake.texts_asked(), Vec::<String>::new());
}

#[test]
fn neg_no_answer_holds_a_path() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    user_skill(&setup, "mine", "");
    project_skill(&root, "theirs", b"text");
    project_skill(&root, "bad", b"\xff");
    plugin_skill(&setup);
    let table = setup.real_table();

    for (op, args) in [
        (OpName::SkillsList, json!({"project": key})),
        (OpName::SkillsInfo, json!({"name": "mine", "project": key})),
        (
            OpName::SkillsInfo,
            json!({"name": "theirs", "project": key}),
        ),
        (OpName::SkillsInfo, json!({"name": "bad", "project": key})),
        (
            OpName::SkillsInfo,
            json!({"name": "brought", "plugin": "p@m"}),
        ),
    ] {
        let text = call(&table, op, args).unwrap().to_string();

        for path in [&root, &setup.claude(), &setup.dir.tmp.path().to_path_buf()] {
            // As it is, and as JSON writes it (Windows: the backslashes doubled).
            let path = path.to_str().unwrap();
            let written = serde_json::to_string(path).unwrap();
            assert!(!text.contains(path), "{text}");
            assert!(!text.contains(written.trim_matches('"')), "{text}");
        }
    }
}

/// A row named `name` from `source`, of a project folder when `folder` is one.
fn entry(name: &str, source: SkillSource, folder: Option<&str>) -> SkillEntry {
    SkillEntry {
        row: SkillRow {
            name: name.to_owned(),
            menu_name: None,
            settable: true,
            sources: vec![source],
            plugin: None,
            description: None,
            user_invocable: true,
            model_invocable: true,
        },
        folder: folder.map(str::to_owned),
        headers: Vec::new(),
    }
}
