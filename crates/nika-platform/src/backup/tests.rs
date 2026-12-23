//! Tests of the backups: the stamp, the copy and what pruning removes and leaves alone.

use std::fs;
use std::path::{Path, PathBuf};

use super::{
    BACKUP_KEEP, BACKUP_MAX, backup_file, backup_stamp, begin_backup, iso_stamp, prune_backups,
};
use crate::private_fs::FsError;
use crate::private_fs::tests::{link_to_dir, link_to_file, me, not_me};
use crate::testing::TempDir;

const STAMP: &str = "20260101T000000Z";

/// Makes the folder `dir/name` holding one file that carries its name.
fn stamp_folder(dir: &Path, name: &str) {
    fs::create_dir(dir.join(name)).unwrap();
    #[cfg(unix)]
    chmod(&dir.join(name), 0o700);
    fs::write(dir.join(name).join("CLAUDE.md"), name).unwrap();
}

#[cfg(unix)]
fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

/// A temp folder and a backups folder in it that is not there yet.
fn backups() -> (TempDir, PathBuf) {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("backups");
    (tmp, dir)
}

/// The names in `dir`, sorted.
fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn pos_iso_stamp_values() {
    assert_eq!(iso_stamp(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(iso_stamp(1_000_000_000_123), "2001-09-09T01:46:40.123Z");
}

#[test]
fn neg_iso_stamp_keeps_the_leap_day_and_the_last_millisecond() {
    assert_eq!(iso_stamp(1_709_251_199_999), "2024-02-29T23:59:59.999Z");
}

#[test]
fn pos_backup_stamp_values() {
    assert_eq!(backup_stamp(0), "19700101T000000Z");
    assert_eq!(backup_stamp(1_000_000_000), "20010909T014640Z");
    assert_eq!(backup_stamp(951_782_400), "20000229T000000Z");
    assert_eq!(backup_stamp(1_709_251_199), "20240229T235959Z");
    assert_eq!(backup_stamp(1_767_225_599), "20251231T235959Z");
}

#[test]
fn pos_the_limits_are_those_of_rule_11() {
    assert_eq!((BACKUP_KEEP, BACKUP_MAX), (10, 1_048_576));
}

#[test]
fn pos_begin_backup_adds_a_suffix_on_a_collision() {
    let (_tmp, dir) = backups();
    assert_eq!(begin_backup(&dir, STAMP, &me()), Ok(dir.join(STAMP)));
    let second = dir.join(format!("{STAMP}-1"));
    assert_eq!(begin_backup(&dir, STAMP, &me()), Ok(second.clone()));
    #[cfg(unix)]
    for folder in [dir.clone(), dir.join(STAMP), second] {
        assert_eq!(mode(&folder), 0o700);
    }
}

#[test]
fn neg_begin_backup_never_reuses_a_name_and_gives_up_after_99() {
    let (tmp, dir) = backups();
    begin_backup(&dir, STAMP, &me()).unwrap();
    // A link that leads nowhere takes its name like a folder does.
    link_to_dir(&tmp.path().join("missing"), &dir.join(format!("{STAMP}-1")));
    assert_eq!(
        begin_backup(&dir, STAMP, &me()),
        Ok(dir.join(format!("{STAMP}-2")))
    );
    for n in 3..=99 {
        fs::create_dir(dir.join(format!("{STAMP}-{n}"))).unwrap();
    }
    assert_eq!(begin_backup(&dir, STAMP, &me()), Err(FsError::Exists));
    assert!(!tmp.path().join("missing").exists());
}

#[test]
fn neg_begin_backup_refuses_a_name_that_is_no_stamp() {
    let (_tmp, dir) = backups();
    for stamp in ["", "../x", "20260101T000000Z-1", "a/b"] {
        assert_eq!(
            begin_backup(&dir, stamp, &me()),
            Err(FsError::BadName),
            "{stamp:?}"
        );
    }
    assert!(!dir.exists());
}

#[test]
fn neg_begin_backup_refuses_a_linked_backups_folder() {
    let (tmp, dir) = backups();
    let real = tmp.path().join("real");
    fs::create_dir(&real).unwrap();
    link_to_dir(&real, &dir);
    assert_eq!(begin_backup(&dir, STAMP, &me()), Err(FsError::Link));
    assert_eq!(listing(&real), Vec::<String>::new());
}

#[test]
fn pos_backup_file_copies_bytes_and_none_when_absent() {
    let (tmp, dir) = backups();
    let set = begin_backup(&dir, STAMP, &me()).unwrap();
    let src = tmp.path().join("settings.local.json");
    fs::write(&src, b"{}\n").unwrap();
    let rel = ".claude/settings.local.json";
    let copy = set.join(".claude").join("settings.local.json");
    assert_eq!(backup_file(&src, &set, rel, &me()), Ok(Some(copy.clone())));
    assert_eq!(fs::read(&copy).unwrap(), b"{}\n");
    #[cfg(unix)]
    {
        assert_eq!(mode(&copy), 0o600);
        assert_eq!(mode(&set.join(".claude")), 0o700);
    }
    let absent = tmp.path().join("CLAUDE.md");
    assert_eq!(backup_file(&absent, &set, "CLAUDE.md", &me()), Ok(None));
    assert_eq!(listing(&set), [".claude"]);
}

#[test]
fn neg_backup_file_refuses_a_link_and_an_oversize_source() {
    let (tmp, dir) = backups();
    let set = begin_backup(&dir, STAMP, &me()).unwrap();
    let secret = tmp.path().join("secret");
    fs::write(&secret, b"SECRET").unwrap();
    let link = tmp.path().join("link");
    link_to_file(&secret, &link);
    assert_eq!(backup_file(&link, &set, "a/f", &me()), Err(FsError::Link));
    let big = tmp.path().join("big");
    fs::write(&big, vec![0_u8; 1_048_577]).unwrap();
    assert_eq!(
        backup_file(&big, &set, "a/f", &me()),
        Err(FsError::TooLarge)
    );
    assert_eq!(listing(&set), Vec::<String>::new());
}

#[test]
fn neg_backup_file_refuses_a_bad_name_and_a_linked_folder_in_the_set() {
    let (tmp, dir) = backups();
    let set = begin_backup(&dir, STAMP, &me()).unwrap();
    let src = tmp.path().join("f");
    fs::write(&src, b"x").unwrap();
    for rel in ["", "../f", "a//f"] {
        assert_eq!(
            backup_file(&src, &set, rel, &me()),
            Err(FsError::BadName),
            "{rel:?}"
        );
    }
    let outside = TempDir::new().unwrap();
    link_to_dir(outside.path(), &set.join("a"));
    assert_eq!(backup_file(&src, &set, "a/f", &me()), Err(FsError::Link));
    assert_eq!(listing(outside.path()), Vec::<String>::new());
}

#[test]
fn pos_prune_removes_exactly_the_oldest_beyond_keep_and_orders_suffixes_numerically() {
    let (_tmp, dir) = backups();
    begin_backup(&dir, STAMP, &me()).unwrap();
    for name in [
        "20260101T000000Z-2",
        "20260101T000000Z-10",
        "20260102T000000Z",
    ] {
        stamp_folder(&dir, name);
    }
    assert_eq!(
        prune_backups(&dir, 2, "", &me()),
        Ok(vec![STAMP.to_owned(), "20260101T000000Z-2".to_owned()])
    );
    assert_eq!(listing(&dir), ["20260101T000000Z-10", "20260102T000000Z"]);
    for name in listing(&dir) {
        assert_eq!(
            fs::read_to_string(dir.join(&name).join("CLAUDE.md")).unwrap(),
            name
        );
    }
    assert_eq!(prune_backups(&dir, BACKUP_KEEP, "", &me()), Ok(vec![]));
}

#[test]
fn pos_prune_never_removes_current_and_a_missing_folder_is_nothing() {
    let (_tmp, dir) = backups();
    assert_eq!(prune_backups(&dir, 0, "", &me()), Ok(vec![]));
    assert!(!dir.exists());
    begin_backup(&dir, STAMP, &me()).unwrap();
    for name in ["20260102T000000Z", "20260103T000000Z"] {
        stamp_folder(&dir, name);
    }
    // `current` counts among the folders and is skipped, not replaced by the next one.
    assert_eq!(
        prune_backups(&dir, 1, STAMP, &me()),
        Ok(vec!["20260102T000000Z".to_owned()])
    );
    assert_eq!(listing(&dir), [STAMP, "20260103T000000Z"]);
    assert_eq!(
        prune_backups(&dir, 0, STAMP, &me()),
        Ok(vec!["20260103T000000Z".to_owned()])
    );
    assert_eq!(listing(&dir), [STAMP]);
}

/// Under a umask of 002 a plain folder is group-writable, and it is a backup all the same.
#[cfg(unix)]
#[test]
fn pos_prune_counts_a_group_writable_stamp_folder() {
    let (_tmp, dir) = backups();
    begin_backup(&dir, "20260102T000000Z", &me()).unwrap();
    stamp_folder(&dir, STAMP);
    chmod(&dir.join(STAMP), 0o770);
    assert_eq!(
        prune_backups(&dir, 1, "", &me()),
        Ok(vec![STAMP.to_owned()])
    );
    assert_eq!(listing(&dir), ["20260102T000000Z"]);
}

#[test]
fn neg_prune_never_follows_or_deletes_a_link_a_file_a_foreign_name_or_a_look_alike() {
    let (tmp, dir) = backups();
    begin_backup(&dir, "20250104T000000Z", &me()).unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"KEEP").unwrap();
    let linked = dir.join("20250101T000000Z");
    #[cfg(unix)]
    link_to_dir(&outside, &linked);
    #[cfg(windows)]
    crate::testing::windows::make_junction(&linked, &outside).unwrap();
    fs::write(dir.join("20250102T000000Z"), b"a file").unwrap();
    let mut others = vec![
        "notes",
        "20250103T000000Z-100",
        "20250103T000000Z-",
        "20250103T000000Z-1a",
        "20250103T000000",
        "x20250103T000000Z",
        "20250103T000000Z.bak",
    ];
    // Windows takes no `:` in a name.
    if cfg!(not(windows)) {
        others.push("2025-01-03T00:00:00Z");
    }
    for name in &others {
        stamp_folder(&dir, name);
    }
    assert_eq!(
        prune_backups(&dir, 0, "", &me()),
        Ok(vec!["20250104T000000Z".to_owned()])
    );
    let mut left = others.clone();
    left.extend(["20250101T000000Z", "20250102T000000Z"]);
    left.sort_unstable();
    assert_eq!(listing(&dir), left);
    assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"KEEP");
}

#[test]
fn neg_prune_refuses_a_linked_or_loose_backups_folder() {
    let (tmp, dir) = backups();
    let real = tmp.path().join("real");
    begin_backup(&real, STAMP, &me()).unwrap();
    link_to_dir(&real, &dir);
    assert_eq!(prune_backups(&dir, 0, "", &me()), Err(FsError::Link));
    assert_eq!(
        prune_backups(&real, 0, "", &not_me()),
        Err(FsError::ForeignOwner)
    );
    #[cfg(unix)]
    {
        chmod(&real, 0o770);
        assert_eq!(prune_backups(&real, 0, "", &me()), Err(FsError::LooseMode));
    }
    assert_eq!(listing(&real), [STAMP]);
}
