//! What a preview and an apply refuse before anything is written: texts, names, arguments,
//! places and files.

use std::fs;
use std::path::PathBuf;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ops::OpName;
use serde_json::json;

use super::{NEW, OLD, Rig, conflict, refused};
use crate::features::extensions::tests::{call, error};

const NO_CONTROL: &str = "holds a control character";
const TOO_LARGE: &str = "must be at most 65536 bytes";
const NO_HEADER: &str = "must start with a closed --- header that has a description";

fn bad_text(why: &str) -> ErrorBody {
    let detail = json!({"field": "text", "why": why});
    error(ErrorCode::Invalid, None, Some(detail))
}

#[test]
fn neg_texts() {
    let rig = Rig::new();
    let large = format!("{NEW}{}", "a".repeat(65_537 - NEW.len()));
    assert_eq!(large.len(), 65_537);
    for (text, why) in [
        (format!("{NEW}\u{202e}"), NO_CONTROL),
        (format!("{NEW}\u{0}"), NO_CONTROL),
        (format!("{NEW}a\rb\n"), NO_CONTROL),
        (format!("{NEW}a\r\r\n"), NO_CONTROL),
        (large, TOO_LARGE),
        ("no header\n".to_owned(), NO_HEADER),
        ("---\ndescription: open\n".to_owned(), NO_HEADER),
        ("---\nname: demo\n---\n".to_owned(), NO_HEADER),
        ("---\ndescription:   \n---\n".to_owned(), NO_HEADER),
        ("---\ndescription: \"\"\n---\n".to_owned(), NO_HEADER),
    ] {
        let shown: String = text.chars().take(60).collect();
        assert_eq!(rig.preview(&text), Err(bad_text(why)), "{shown:?}");
        let answer = rig.apply(&text, &"0".repeat(64));
        assert_eq!(answer, Err(bad_text(why)), "{shown:?}");
    }
    assert_eq!(rig.on_disk(), OLD.as_bytes());
    // The bound itself is taken.
    let most = format!("{NEW}{}", "a".repeat(65_536 - NEW.len()));
    assert!(rig.preview(&most).is_ok());
}

#[test]
fn neg_a_text_that_is_too_large_with_the_files_line_ends() {
    let rig = Rig::new();
    rig.put(OLD.replace('\n', "\r\n").as_bytes());
    let text = format!("{NEW}{}", "a\n".repeat((65_000 - NEW.len()) / 2));
    assert!(text.len() <= 65_000 && text.replace('\n', "\r\n").len() > 65_536);

    assert_eq!(rig.preview(&text), Err(bad_text(TOO_LARGE)));
    let answer = rig.apply(&text, &"0".repeat(64));
    assert_eq!(answer, Err(bad_text(TOO_LARGE)));
}

#[test]
fn neg_a_header_that_the_files_line_ends_push_out_of_sight() {
    let rig = Rig::new();
    rig.put(OLD.replace('\n', "\r\n").as_bytes());
    // Closed within the first 4,096 bytes with LF line ends, after them with CRLF.
    let text = format!("---\ndescription: d\n{}---\n", "#\n".repeat(1_900));
    assert!(text.len() < 4_096 && text.replace('\n', "\r\n").len() > 4_096);

    assert_eq!(rig.preview(&text), Err(bad_text(NO_HEADER)));
}

#[test]
fn neg_a_skill_of_another_place() {
    let rig = Rig::new();
    let put = |path: PathBuf| {
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("SKILL.md"), OLD).unwrap();
    };
    put(rig.setup.claude().join("skills/mine"));
    let plugin = rig.setup.plugin("p@m", "{}");
    put(plugin.join("skills/brought"));
    let elsewhere = rig.root.join("elsewhere");
    put(elsewhere.clone());
    #[cfg(unix)]
    std::os::unix::fs::symlink(&elsewhere, rig.root.join(".claude/skills/linked")).unwrap();

    for name in ["mine", "brought", "linked", "unknown", "Demo"] {
        let args = json!({"project": rig.key, "name": name, "text": NEW});
        let answer = call(&rig.table, OpName::SkillsPreview, args);
        assert_eq!(answer, Err(conflict("skill-missing")), "{name}");
    }
}

#[test]
fn neg_a_project_that_is_not_there() {
    let rig = Rig::new();
    let not_found = error(ErrorCode::NotFound, None, None);
    let args = json!({"project": "0123456789abcdef", "name": "demo", "text": NEW});
    let answer = call(&rig.table, OpName::SkillsPreview, args);
    assert_eq!(answer, Err(not_found.clone()));

    let hash = rig.hash(NEW);
    fs::remove_dir_all(&rig.root).unwrap();
    assert_eq!(rig.preview(NEW), Err(not_found.clone()));
    assert_eq!(rig.apply(NEW, &hash), Err(not_found));
    assert!(!rig.root.exists(), "nothing is made again");
}

#[test]
fn neg_a_name_with_a_path_never_reaches_the_disk() {
    let rig = Rig::new();
    let detail = json!({"field": "name", "why": "must be a skill name"});
    let invalid = error(ErrorCode::Invalid, None, Some(detail));
    for name in [
        json!("../x"),
        json!("a/b"),
        json!("C:x"),
        json!(""),
        json!(5),
    ] {
        let args = json!({"project": rig.key, "name": name, "text": NEW});
        let answer = call(&rig.table, OpName::SkillsPreview, args.clone());
        assert_eq!(answer, Err(invalid.clone()), "{name}");
        let mut args = args;
        args["hash"] = json!("0");
        let answer = call(&rig.table, OpName::SkillsApply, args);
        assert_eq!(answer, Err(invalid.clone()), "{name}");
    }
    assert_eq!(rig.files.reads(), 0);
}

#[test]
fn neg_other_arguments_are_refused() {
    let rig = Rig::new();
    let (key, hash) = (&rig.key, rig.hash(NEW));
    for (op, args) in [
        (OpName::SkillsPreview, json!([])),
        (OpName::SkillsPreview, json!({"name": "demo", "text": NEW})),
        (
            OpName::SkillsPreview,
            json!({"project": key, "name": "demo"}),
        ),
        (
            OpName::SkillsPreview,
            json!({"project": key, "name": "demo", "text": 5}),
        ),
        (
            OpName::SkillsPreview,
            json!({"project": key, "name": "demo", "text": NEW, "hash": hash}),
        ),
        (
            OpName::SkillsApply,
            json!({"project": key, "name": "demo", "text": NEW}),
        ),
        (
            OpName::SkillsApply,
            json!({"project": key, "name": "demo", "text": NEW, "hash": 5}),
        ),
        (
            OpName::SkillsApply,
            json!({"project": key, "name": "demo", "text": NEW, "hash": hash, "file": "x"}),
        ),
    ] {
        let answer = call(&rig.table, op, args.clone()).map_err(|e| e.code);
        assert_eq!(answer, Err(ErrorCode::Invalid), "{args}");
    }
    assert_eq!(rig.on_disk(), OLD.as_bytes());
}

#[test]
fn neg_a_file_that_cannot_be_kept() {
    let rig = Rig::new();
    let large = vec![b'a'; 65_537];
    for (bytes, why) in [
        (b"a\r\nb\n".to_vec(), "mixed-line-ends"),
        (b"a\x07\n".to_vec(), "control-character"),
        (b"\xff".to_vec(), "not-utf8"),
        (large, "too-large"),
    ] {
        rig.put(&bytes);

        assert_eq!(rig.preview(NEW), Err(refused(why)), "{why}");
        let answer = rig.apply(NEW, &"0".repeat(64));
        assert_eq!(answer, Err(refused(why)), "{why}");

        assert_eq!(rig.on_disk(), bytes, "{why}");
    }
    assert_eq!(rig.sets(), Vec::<String>::new());
}
