//! The text of a project's skill at its edges: a byte order mark, no byte at all, and links.

use serde_json::json;

use super::{info, project_skill};
use crate::features::extensions::tests::Setup;

#[test]
fn pos_a_byte_order_mark_and_an_empty_file_are_shown_as_they_are() {
    let setup = Setup::new();
    let (key, root) = setup.project();
    let marked = "\u{feff}---\ndescription: here\n---\n";
    for (folder, text) in [("marked", marked), ("empty", "")] {
        project_skill(&root, folder, text.as_bytes());

        let answer = info(&setup, json!({"name": folder, "project": key})).unwrap();

        let got = (&answer["body"], &answer["editable"], &answer["reason"]);
        assert_eq!(got, (&json!(text), &json!(true), &json!(null)), "{folder}");
    }
}

#[cfg(unix)]
#[test]
fn neg_a_linked_file_and_a_linked_folder_are_not_read() {
    use std::os::unix::fs::symlink;

    use nika_kernel::view::SkillReason;

    use super::library;
    use crate::features::extensions::domain::Library;

    let setup = Setup::new();
    let (_, root) = setup.project();
    project_skill(&root, "real", b"text");
    let skills = root.join(".claude/skills");
    std::fs::create_dir(skills.join("linked-file")).unwrap();
    symlink(
        skills.join("real/SKILL.md"),
        skills.join("linked-file/SKILL.md"),
    )
    .unwrap();
    symlink(skills.join("real"), skills.join("linked-folder")).unwrap();

    for folder in ["linked-file", "linked-folder"] {
        assert_eq!(
            library(&setup).skill_text(&root, folder),
            Err(SkillReason::Refused),
            "{folder}"
        );
    }
}
