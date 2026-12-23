//! Tests of the listing of the templates folder, over real folders.

use std::fs;
use std::path::Path;

use nika_kernel::ids::TemplateName;
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;

use super::*;

/// A templates folder in a temp folder, not yet made.
fn dir() -> (TempDir, OsTemplates) {
    let tmp = TempDir::new().unwrap();
    let templates = OsTemplates::new(tmp.path().join("templates"), current_owner().unwrap());
    (tmp, templates)
}

fn folder(tmp: &TempDir) -> std::path::PathBuf {
    let folder = tmp.path().join("templates");
    fs::create_dir(&folder).unwrap();
    folder
}

fn write(folder: &Path, name: &str) {
    fs::write(folder.join(name), "text").unwrap();
}

fn names(templates: &OsTemplates) -> Vec<String> {
    templates
        .names()
        .iter()
        .map(|name: &TemplateName| name.as_str().to_owned())
        .collect()
}

#[test]
fn pos_templates_are_sorted_regular_files_with_template_names() {
    let (tmp, templates) = dir();
    let folder = folder(&tmp);
    for name in ["b.md", "a.md", "A_1.md"] {
        write(&folder, name);
    }

    assert_eq!(names(&templates), ["A_1.md", "a.md", "b.md"]);
}

#[test]
fn pos_templates_stop_at_50() {
    let (tmp, templates) = dir();
    let folder = folder(&tmp);
    for n in 0..51 {
        write(&folder, &format!("t{n:02}.md"));
    }

    let listed = names(&templates);

    let expected: Vec<String> = (0..50).map(|n| format!("t{n:02}.md")).collect();
    assert_eq!(listed, expected);
}

#[test]
fn neg_templates_skip_what_is_not_a_plain_template() {
    let (tmp, templates) = dir();
    let folder = folder(&tmp);
    let outside = tmp.path().join("outside.md");
    fs::write(&outside, "text").unwrap();
    fs::create_dir(folder.join("y.md")).unwrap();
    write(&folder, "z.md");
    fs::hard_link(folder.join("z.md"), tmp.path().join("z-again.md")).unwrap();
    for name in ["bad name.md", "x.txt", ".md"] {
        write(&folder, name);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, folder.join("x.md")).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(folder.join("f.md"))
            .status()
            .unwrap();
        assert!(made.success(), "mkfifo: {made:?}");
    }
    write(&folder, "ok.md");

    assert_eq!(names(&templates), ["ok.md"]);
}

#[cfg(windows)]
#[test]
fn neg_a_reserved_device_name_is_no_template_name() {
    assert_eq!(named("CON.md"), None);
    // Capital letters alone are no reason to refuse a name.
    assert!(named("CONFIG.md").is_some());
}

#[test]
fn neg_templates_folder_missing_or_linked_is_empty() {
    let (tmp, templates) = dir();
    assert_eq!(names(&templates), [] as [&str; 0]);

    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    write(&elsewhere, "ok.md");
    let link = tmp.path().join("templates");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    #[cfg(windows)]
    nika_platform::testing::windows::make_junction(&link, &elsewhere).unwrap();

    assert_eq!(names(&templates), [] as [&str; 0]);
}
