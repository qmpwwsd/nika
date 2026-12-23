//! Tests of the writes into a project: what is written, what is refused and what happens when a
//! folder is swapped for a link in the middle of a write.

#[cfg(unix)]
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use super::{LIST_READ_MAX, NewFile, NodeKind, ProjectRoot, is_below};
use crate::paths::real_path;
use crate::private_fs::FsError;
use crate::private_fs::tests::{link_to_dir, link_to_file, me, not_me};
use crate::testing::TempDir;

#[cfg(windows)]
mod windows;

/// A new project folder, and its real path: macOS temp folders sit behind a link.
fn project() -> (TempDir, PathBuf, ProjectRoot) {
    let tmp = TempDir::new().unwrap();
    let real = real_path(tmp.path()).unwrap();
    let root = ProjectRoot::open(tmp.path(), &me()).unwrap();
    (tmp, real, root)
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

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[cfg(unix)]
fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn pos_write_creates_folders_and_writes_atomically_with_no_temp_left() {
    let (_tmp, real, root) = project();
    let target = real.join("rules").join("deep").join("a.md");
    assert_eq!(
        root.write("rules/deep/a.md", b"x", NewFile::Shared),
        Ok(target.clone())
    );
    assert_eq!(fs::read(&target).unwrap(), b"x");
    assert_eq!(listing(&real.join("rules").join("deep")), ["a.md"]);
    #[cfg(unix)]
    {
        assert_eq!(mode(&real.join("rules")), 0o755);
        assert_eq!(mode(&real.join("rules").join("deep")), 0o755);
        assert_eq!(mode(&target), 0o644);
    }
    assert_eq!(
        root.write("rules/deep/a.md", b"y", NewFile::Shared),
        Ok(target.clone())
    );
    assert_eq!(fs::read(&target).unwrap(), b"y");
    assert_eq!(listing(&real.join("rules").join("deep")), ["a.md"]);
}

#[cfg(unix)]
#[test]
fn pos_new_settings_file_is_private_and_existing_mode_loses_group_and_other_write() {
    let (_tmp, real, root) = project();
    root.write(".claude/settings.local.json", b"{}", NewFile::Private)
        .unwrap();
    assert_eq!(mode(&real.join(".claude/settings.local.json")), 0o600);
    for (before, after, new) in [
        (0o666, 0o644, NewFile::Private),
        (0o640, 0o640, NewFile::Shared),
    ] {
        let file = real.join("f");
        fs::write(&file, b"old").unwrap();
        chmod(&file, before);
        root.write("f", b"new", new).unwrap();
        assert_eq!(mode(&file), after, "{before:o}");
    }
}

#[test]
fn neg_write_refuses_a_linked_folder_a_file_as_folder_and_a_missing_root() {
    let (_tmp, real, root) = project();
    let outside = TempDir::new().unwrap();
    fs::write(outside.path().join("keep.txt"), b"KEEP").unwrap();
    link_to_dir(outside.path(), &real.join(".claude"));
    for rel in [".claude/f", ".claude/deeper/f"] {
        assert_eq!(
            root.write(rel, b"x", NewFile::Shared),
            Err(FsError::Link),
            "{rel}"
        );
    }
    assert_eq!(listing(outside.path()), ["keep.txt"]);
    fs::write(real.join("rules"), b"a file").unwrap();
    assert_eq!(
        root.write("rules/a.md", b"x", NewFile::Shared),
        Err(FsError::NotADir)
    );
    assert_eq!(fs::read(real.join("rules")).unwrap(), b"a file");
    let missing = ProjectRoot::open(&real.join("missing"), &me());
    assert_eq!(
        missing.err(),
        Some(FsError::Io(std::io::ErrorKind::NotFound))
    );
}

#[test]
fn neg_write_refuses_linked_hard_linked_and_fifo_targets() {
    let (_tmp, real, root) = project();
    let decoy = TempDir::new().unwrap();
    let secret = decoy.path().join("secret");
    fs::write(&secret, b"SECRET").unwrap();
    link_to_file(&secret, &real.join("linked"));
    fs::hard_link(&secret, real.join("hard")).unwrap();
    fs::create_dir(real.join("folder")).unwrap();
    for (rel, refusal) in [
        ("linked", FsError::Link),
        ("hard", FsError::NotRegular),
        ("folder", FsError::NotRegular),
    ] {
        assert_eq!(
            root.write(rel, b"owned", NewFile::Shared),
            Err(refusal),
            "{rel}"
        );
    }
    #[cfg(unix)]
    {
        crate::private_fs::tests::make_fifo(&real.join("fifo"));
        assert_eq!(
            root.write("fifo", b"owned", NewFile::Shared),
            Err(FsError::NotRegular)
        );
    }
    assert_eq!(fs::read(&secret).unwrap(), b"SECRET");
}

#[test]
fn neg_write_refuses_bad_relative_paths() {
    let (_tmp, real, root) = project();
    for rel in ["", "/abs", "a//b", "./a", "a/../b", "..", "a\\b", "a\0b"] {
        assert_eq!(
            root.write(rel, b"x", NewFile::Shared),
            Err(FsError::BadName),
            "{rel:?}"
        );
    }
    assert_eq!(listing(&real), Vec::<String>::new());
}

#[test]
fn neg_open_refuses_a_root_of_another_user() {
    let tmp = TempDir::new().unwrap();
    let got = ProjectRoot::open(tmp.path(), &not_me());
    assert_eq!(got.err(), Some(FsError::ForeignOwner));
}

#[test]
fn neg_root_that_is_a_link_or_a_file_is_refused() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("dir");
    fs::create_dir(&dir).unwrap();
    let link = tmp.path().join("link");
    link_to_dir(&dir, &link);
    let file = tmp.path().join("file");
    fs::write(&file, b"x").unwrap();
    assert_eq!(ProjectRoot::open(&link, &me()).err(), Some(FsError::Link));
    assert_eq!(
        ProjectRoot::open(&file, &me()).err(),
        Some(FsError::NotADir)
    );
}

/// What `open` makes of `root` with a separator at its end.
fn open_with_separator(root: &Path) -> Result<ProjectRoot, FsError> {
    let mut given = root.as_os_str().to_owned();
    given.push(std::path::MAIN_SEPARATOR_STR);
    ProjectRoot::open(Path::new(&given), &me())
}

#[test]
fn pos_open_takes_a_folder_that_ends_in_a_separator() {
    let (tmp, real, _root) = project();
    let opened = open_with_separator(tmp.path()).unwrap();
    assert_eq!(opened.write("a", b"x", NewFile::Shared), Ok(real.join("a")));
}

#[test]
fn neg_open_takes_a_link_that_ends_in_a_separator_on_unix_and_refuses_it_on_windows() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("dir");
    fs::create_dir(&dir).unwrap();
    let link = tmp.path().join("link");
    link_to_dir(&dir, &link);
    let opened = open_with_separator(&link);
    if cfg!(windows) {
        assert_eq!(opened.err(), Some(FsError::Link));
    } else {
        assert_eq!(
            opened.unwrap().write("a", b"x", NewFile::Shared),
            Ok(real_path(&dir).unwrap().join("a"))
        );
    }
}

/// Windows asks the host of a network path for it as soon as it is touched, and offers it the
/// user's login.
#[cfg(windows)]
#[test]
fn neg_open_refuses_a_network_root_and_a_rewritten_root() {
    let tmp = TempDir::new().unwrap();
    let rewritten = tmp.path().join("demo.");
    for root in [
        Path::new(r"\\127.0.0.1\nika-none\p"),
        Path::new("//127.0.0.1/nika-none/p"),
        &rewritten,
    ] {
        let got = ProjectRoot::open(root, &me());
        assert_eq!(got.err(), Some(FsError::BadName), "{}", root.display());
    }
}

#[test]
fn neg_a_rename_that_fails_leaves_no_temp_file() {
    let (_tmp, real, root) = project();
    let target = real.join("f");
    let hook = || fs::create_dir(&target).unwrap();
    let got = root.write_inner("f", b"x", NewFile::Shared, &hook, &|| {});
    #[cfg(unix)]
    assert_eq!(got, Err(FsError::Io(std::io::ErrorKind::IsADirectory)));
    #[cfg(windows)]
    assert!(matches!(got, Err(FsError::Io(_))), "{got:?}");
    assert_eq!(listing(&real), ["f"]);
    assert!(target.is_dir());
}

#[cfg(unix)]
#[test]
fn pos_project_folder_modes_on_disk() {
    let (_tmp, real, root) = project();
    chmod(&real, 0o755);
    assert!(root.write("f", b"x", NewFile::Shared).is_ok());
    // A new folder's group is the group of the folder it is made in.
    chmod(&real, 0o775);
    let got = root.write("f", b"y", NewFile::Shared);
    if cfg!(target_os = "linux") {
        assert!(got.is_ok(), "{got:?}");
    } else {
        assert_eq!(got, Err(FsError::LooseMode));
    }
}

#[cfg(unix)]
#[test]
fn neg_world_writable_project_folders() {
    for loose in [0o777, 0o757] {
        let (_tmp, real, root) = project();
        fs::create_dir(real.join("rules")).unwrap();
        chmod(&real.join("rules"), loose);
        assert_eq!(
            root.write("rules/a.md", b"x", NewFile::Shared),
            Err(FsError::LooseMode),
            "{loose:o}"
        );
        assert_eq!(listing(&real.join("rules")), Vec::<String>::new());
    }
}

/// A project with a real `a/b`, and an outside folder holding the decoy `b/f` and `keep.txt`.
#[cfg(unix)]
fn swap_stage() -> (TempDir, PathBuf, ProjectRoot, TempDir) {
    let (tmp, real, root) = project();
    fs::create_dir_all(real.join("a/b")).unwrap();
    let outside = TempDir::new().unwrap();
    fs::create_dir(outside.path().join("b")).unwrap();
    fs::write(outside.path().join("b/f"), b"KEEP").unwrap();
    fs::write(outside.path().join("keep.txt"), b"KEEP").unwrap();
    (tmp, real, root, outside)
}

#[cfg(unix)]
#[test]
fn neg_swap_to_a_link_between_check_and_temp_is_escaped_and_nothing_stays_outside() {
    let (_tmp, real, root, outside) = swap_stage();
    let hook = || {
        fs::rename(real.join("a"), real.join("a-old")).unwrap();
        link_to_dir(outside.path(), &real.join("a"));
    };
    assert_eq!(
        root.write_inner("a/b/f", b"owned", NewFile::Shared, &hook, &|| {}),
        Err(FsError::Escaped)
    );
    // The rename replaced the decoy of the same name and the check removed it (the residual of
    // Ruling E2-P2; ADR 0028, FS-2). No temp file is left either.
    assert_eq!(listing(&outside.path().join("b")), Vec::<String>::new());
    assert_eq!(fs::read(outside.path().join("keep.txt")).unwrap(), b"KEEP");

    let (_tmp, real, root, _outside) = swap_stage();
    assert!(root.write("a/b/f", b"owned", NewFile::Shared).is_ok());
    assert_eq!(fs::read(real.join("a/b/f")).unwrap(), b"owned");
}

/// Writes `a/b/f` while `a` is a link to the outside folder, from after the checks until just
/// before what was written is checked.
#[cfg(unix)]
fn write_under_an_undone_swap(
    real: &Path,
    root: &ProjectRoot,
    outside: &Path,
) -> Result<PathBuf, FsError> {
    let swap = || {
        fs::rename(real.join("a"), real.join("a-old")).unwrap();
        link_to_dir(outside, &real.join("a"));
    };
    let undo = || {
        fs::remove_file(real.join("a")).unwrap();
        fs::rename(real.join("a-old"), real.join("a")).unwrap();
    };
    root.write_inner("a/b/f", b"owned", NewFile::Shared, &swap, &undo)
}

#[cfg(unix)]
#[test]
fn neg_swap_that_is_undone_before_the_check_is_not_ok() {
    let (_tmp, real, root, outside) = swap_stage();
    fs::write(real.join("a/b/f"), b"OLD").unwrap();
    assert_eq!(
        write_under_an_undone_swap(&real, &root, outside.path()),
        Err(FsError::Escaped)
    );
    assert_eq!(fs::read(real.join("a/b/f")).unwrap(), b"OLD");
}

#[cfg(unix)]
#[test]
fn neg_swap_that_is_undone_with_no_file_there_is_not_ok() {
    let (_tmp, real, root, outside) = swap_stage();
    assert_eq!(
        write_under_an_undone_swap(&real, &root, outside.path()),
        Err(FsError::Escaped)
    );
    assert_eq!(listing(&real.join("a/b")), Vec::<String>::new());
}

/// The folder flush fails on a link and does not follow it, and that failure does not hide that
/// the write left the project.
#[cfg(unix)]
#[test]
fn neg_a_failed_flush_does_not_hide_an_escape() {
    let (_tmp, real, root) = project();
    fs::create_dir(real.join("a")).unwrap();
    let outside = TempDir::new().unwrap();
    let swap = || {
        fs::rename(real.join("a"), real.join("a-old")).unwrap();
        link_to_dir(outside.path(), &real.join("a"));
    };
    assert_eq!(
        root.write_inner("a/f", b"owned", NewFile::Shared, &swap, &|| {}),
        Err(FsError::Escaped)
    );
    assert_eq!(listing(outside.path()), Vec::<String>::new());
    assert!(super::sys::sync_folder(&real.join("a")).is_err());
}

/// The swap comes after the rename, so what the outside folder holds under the target's name is
/// not what nika wrote.
#[cfg(unix)]
#[test]
fn neg_swap_after_the_rename_leaves_an_outside_file_nika_did_not_write() {
    let (_tmp, real, root, outside) = swap_stage();
    let hook = || {
        fs::rename(real.join("a"), real.join("a-old")).unwrap();
        link_to_dir(outside.path(), &real.join("a"));
    };
    assert_eq!(
        root.write_inner("a/b/f", b"owned", NewFile::Shared, &|| {}, &hook),
        Err(FsError::Escaped)
    );
    assert_eq!(fs::read(outside.path().join("b/f")).unwrap(), b"KEEP");
}

#[cfg(unix)]
#[test]
fn neg_a_link_put_at_the_target_after_the_rename_stays() {
    let (_tmp, real, root) = project();
    let outside = TempDir::new().unwrap();
    let secret = outside.path().join("secret");
    fs::write(&secret, b"SECRET").unwrap();
    let target = real.join("f");
    let hook = || {
        fs::remove_file(&target).unwrap();
        link_to_file(&secret, &target);
    };
    assert_eq!(
        root.write_inner("f", b"owned", NewFile::Shared, &|| {}, &hook),
        Err(FsError::Escaped)
    );
    assert!(fs::symlink_metadata(&target).unwrap().is_symlink());
    assert_eq!(fs::read(&secret).unwrap(), b"SECRET");
}

#[cfg(unix)]
#[test]
fn neg_a_folder_put_at_the_target_after_the_rename_stays() {
    let (_tmp, real, root) = project();
    let target = real.join("f");
    // Held open until the end: ext4 can give a freed inode number to the next thing made, and
    // the folder would then read as the file nika wrote.
    let held = RefCell::new(None);
    let hook = || {
        *held.borrow_mut() = Some(fs::File::open(&target).unwrap());
        fs::remove_file(&target).unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep.txt"), b"KEEP").unwrap();
    };
    assert_eq!(
        root.write_inner("f", b"owned", NewFile::Shared, &|| {}, &hook),
        Err(FsError::Escaped)
    );
    assert_eq!(fs::read(target.join("keep.txt")).unwrap(), b"KEEP");
}

#[test]
fn pos_a_final_path_below_the_root_is_below_it() {
    for (root, path) in [
        (r"C:\work\demo", r"\\?\C:\work\demo\rules\a.md"),
        (r"C:\work\demo", r"\\?\c:\Work\DEMO\a.md"),
        // A drive's root already ends in the separator.
        (r"C:\", r"\\?\C:\a.md"),
    ] {
        assert!(is_below(path, root), "{path} below {root}");
    }
}

#[test]
fn neg_a_final_path_beside_or_at_the_root_is_not_below_it() {
    for (root, path) in [
        (r"C:\work\demo", r"\\?\C:\work\demo2\a.md"),
        (r"C:\work\demo", r"\\?\C:\work\demo"),
        (r"C:\work\demo", r"\\?\C:\work\demo\"),
        (r"C:\work\demo", r"\\?\C:\work\a.md"),
        (r"C:\work\demo", r"\\?\D:\work\demo\a.md"),
        (r"C:\work\demo", r"\\?\UNC\host\work\demo\a.md"),
    ] {
        assert!(!is_below(path, root), "{path} not below {root}");
    }
}

/// The path of a temp file is the longest of a write, so it is judged before anything is made.
#[cfg(windows)]
#[test]
fn neg_a_temp_path_over_the_windows_limit_is_refused_before_anything_is_made() {
    let (_tmp, real, root) = project();
    let root_units = real.to_str().unwrap().encode_utf16().count();
    // `<root>\new\<name>` is 250 units, the temp file beside it 272.
    let name = "a".repeat(250 - root_units - 5);
    assert_eq!(
        root.write(&format!("new/{name}"), b"x", NewFile::Shared),
        Err(FsError::BadName)
    );
    assert_eq!(listing(&real), Vec::<String>::new());
}

/// S11: junctions below the project root, names Windows rewrites, and a held target. A junction
/// needs no right beyond writing the folder, so these run where symbolic links may not.
#[cfg(windows)]
mod s11 {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::{listing, project};
    use crate::private_fs::FsError;
    use crate::project_fs::NewFile;
    use crate::testing::TempDir;
    use crate::testing::windows::make_junction;

    /// A folder outside every project that holds `keep.txt`.
    fn outside() -> TempDir {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("keep.txt"), b"KEEP").unwrap();
        dir
    }

    /// What a write through a junction left: its answer, the project and the outside folder.
    struct Junctioned {
        got: Result<PathBuf, FsError>,
        // Kept so that the project is not removed, junction and all, before the asserts.
        _project: TempDir,
        outside: TempDir,
    }

    /// Writes `path` while a junction to an outside folder stands at `folder` of the project.
    fn write_through_junction(folder: &str, path: &str) -> Junctioned {
        let (tmp, real, root) = project();
        let outside = outside();
        make_junction(&real.join(folder), outside.path()).unwrap();
        Junctioned {
            got: root.write(path, b"x", NewFile::Shared),
            _project: tmp,
            outside,
        }
    }

    fn assert_untouched(outside: &Path) {
        assert_eq!(listing(outside), ["keep.txt"]);
        assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"KEEP");
    }

    #[test]
    fn pos_s11_control_write_without_junctions_lands_inside() {
        let (_tmp, real, root) = project();
        let writes: [(&str, &[u8], NewFile); 2] = [
            (".claude/settings.local.json", b"{}", NewFile::Private),
            ("rules/orchestration.md", b"x", NewFile::Shared),
        ];
        for (rel, bytes, new) in writes {
            // Twice: a new file, then the same one replaced.
            for _ in 0..2 {
                let target = root.write(rel, bytes, new).unwrap();
                assert!(target.starts_with(&real), "{}", target.display());
                assert_eq!(fs::read(&target).unwrap(), bytes, "{rel}");
            }
        }
    }

    #[test]
    fn neg_s11_junction_at_dot_claude_is_refused() {
        let done = write_through_junction(".claude", ".claude/settings.local.json");
        assert_eq!(done.got, Err(FsError::Link));
        assert_untouched(done.outside.path());
    }

    #[test]
    fn neg_s11_junction_at_rules_is_refused() {
        let done = write_through_junction("rules", "rules/orchestration.md");
        assert_eq!(done.got, Err(FsError::Link));
        assert_untouched(done.outside.path());
    }

    #[test]
    fn neg_s11_junction_swapped_in_before_the_temp_is_escaped() {
        let (_tmp, real, root) = project();
        fs::create_dir(real.join("rules")).unwrap();
        let out = outside();
        fs::write(out.path().join("orchestration.md"), b"KEEP").unwrap();
        let swap = || {
            fs::rename(real.join("rules"), real.join("rules-old")).unwrap();
            make_junction(&real.join("rules"), out.path()).unwrap();
        };
        assert_eq!(
            root.write_inner(
                "rules/orchestration.md",
                b"x",
                NewFile::Shared,
                &swap,
                &|| {}
            ),
            Err(FsError::Escaped)
        );
        // The rename replaced the decoy of the same name and the check removed it (the residual
        // of Ruling E2-P2; ADR 0028, FS-2). No temp file is left either.
        assert_untouched(out.path());
    }

    /// The junction comes after the rename, so what the outside folder holds under the target's
    /// name is not what nika wrote.
    #[test]
    fn neg_s11_junction_swapped_in_after_the_rename_leaves_the_outside_file() {
        let (_tmp, real, root) = project();
        fs::create_dir(real.join("rules")).unwrap();
        let out = outside();
        fs::write(out.path().join("orchestration.md"), b"KEEP").unwrap();
        let swap = || {
            fs::rename(real.join("rules"), real.join("rules-old")).unwrap();
            make_junction(&real.join("rules"), out.path()).unwrap();
        };
        assert_eq!(
            root.write_inner(
                "rules/orchestration.md",
                b"x",
                NewFile::Shared,
                &|| {},
                &swap
            ),
            Err(FsError::Escaped)
        );
        assert_eq!(
            fs::read(out.path().join("orchestration.md")).unwrap(),
            b"KEEP"
        );
    }

    #[test]
    fn neg_s11_junction_put_at_the_target_after_the_rename_stays() {
        let (_tmp, real, root) = project();
        let out = outside();
        let target = real.join("f");
        let swap = || {
            fs::remove_file(&target).unwrap();
            make_junction(&target, out.path()).unwrap();
        };
        assert_eq!(
            root.write_inner("f", b"x", NewFile::Shared, &|| {}, &swap),
            Err(FsError::Escaped)
        );
        assert!(fs::symlink_metadata(&target).unwrap().is_symlink());
        assert_untouched(out.path());
    }

    #[test]
    fn neg_s11_folder_put_at_the_target_after_the_rename_stays() {
        let (_tmp, real, root) = project();
        let target = real.join("f");
        let swap = || {
            fs::remove_file(&target).unwrap();
            fs::create_dir(&target).unwrap();
            fs::write(target.join("keep.txt"), b"KEEP").unwrap();
        };
        assert_eq!(
            root.write_inner("f", b"x", NewFile::Shared, &|| {}, &swap),
            Err(FsError::Escaped)
        );
        assert_untouched(&target);
    }

    #[test]
    fn neg_s11_trailing_dot_space_short_and_reserved_names_are_refused() {
        let (_tmp, real, root) = project();
        fs::create_dir(real.join("rules")).unwrap();
        for rel in [
            "rules/orchestration.md.",
            "rules/orchestration.md ",
            "rules/ORCHES~1.MD",
            "rules/CON.md",
            "rules/a:b",
        ] {
            assert_eq!(
                root.write(rel, b"x", NewFile::Shared),
                Err(FsError::BadName),
                "{rel:?}"
            );
        }
        assert_eq!(listing(&real.join("rules")), Vec::<String>::new());
    }

    /// The target is held with no sharing when the write starts and let go about 60 ms after the
    /// temp file is due, inside the three pauses of the rename.
    #[test]
    fn pos_write_waits_for_a_target_that_is_held_for_a_moment() {
        let (_tmp, real, root) = project();
        let target = real.join("f");
        fs::write(&target, b"old").unwrap();
        let (held, is_held) = mpsc::channel();
        let (start, started) = mpsc::channel();
        let holder = thread::spawn({
            let target = target.clone();
            move || {
                let file = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(target)
                    .unwrap();
                held.send(()).unwrap();
                // Closed without a signal when the write ends before its temp file.
                let _ = started.recv();
                thread::sleep(Duration::from_millis(60));
                drop(file);
            }
        });
        is_held.recv().unwrap();
        let signal = || start.send(()).unwrap();
        let got = root.write_inner("f", b"new", NewFile::Shared, &signal, &|| {});
        drop(start);
        holder.join().unwrap();
        assert_eq!(got, Ok(target.clone()));
        assert_eq!(fs::read(&target).unwrap(), b"new");
    }
}

/// The reads and listings: what is read, what is refused and what a swap in the middle gives.
mod reads {
    use std::fs;
    use std::io;
    use std::path::Path;

    use super::{LIST_READ_MAX, NodeKind, listing, project};
    use crate::private_fs::FsError;
    use crate::private_fs::tests::link_to_file;
    #[cfg(unix)]
    use crate::private_fs::tests::make_fifo;
    use crate::testing::TempDir;

    const SKILL: &str = ".claude/skills/a/SKILL.md";
    const NOT_FOUND: FsError = FsError::Io(io::ErrorKind::NotFound);

    /// A link at `link` to the folder `target`: a symbolic link on Unix, a junction on Windows.
    fn folder_link(target: &Path, link: &Path) {
        #[cfg(unix)]
        crate::private_fs::tests::link_to_dir(target, link);
        #[cfg(windows)]
        crate::testing::windows::make_junction(link, target).unwrap();
    }

    /// Takes the link [`folder_link`] made away, and leaves what it led to.
    fn drop_folder_link(link: &Path) {
        #[cfg(unix)]
        fs::remove_file(link).unwrap();
        #[cfg(windows)]
        fs::remove_dir(link).unwrap();
    }

    /// Writes `bytes` to `<dir>/<rel>`, making the folders on the way.
    fn put(dir: &Path, rel: &str, bytes: &[u8]) {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// A folder outside every project with a `SKILL.md` at the same place below it as [`SKILL`]
    /// has below `.claude/skills`.
    fn outside_skills() -> TempDir {
        let outside = TempDir::new().unwrap();
        put(outside.path(), "a/SKILL.md", b"OUTSIDE");
        outside
    }

    /// Puts `.claude/skills` of the project at `real` aside and a link to `outside` in its place.
    /// `false` when the OS refuses the rename: Windows does while a file below is open.
    fn swap_skills(real: &Path, outside: &Path) -> bool {
        let skills = real.join(".claude/skills");
        let moved = fs::rename(&skills, real.join(".claude/skills-away"));
        if cfg!(unix) {
            moved.as_ref().unwrap();
        }
        let moved = moved.is_ok();
        if moved {
            folder_link(outside, &skills);
        }
        moved
    }

    fn restore_skills(real: &Path) {
        let skills = real.join(".claude/skills");
        drop_folder_link(&skills);
        fs::rename(real.join(".claude/skills-away"), skills).unwrap();
    }

    #[test]
    fn pos_read_gives_the_bytes_below_the_root() {
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"x");
        put(&real, "empty", b"");
        assert_eq!(root.read(SKILL, 1), Ok(b"x".to_vec()));
        assert_eq!(root.read("empty", 1), Ok(Vec::new()));
    }

    #[test]
    fn neg_read_makes_no_folder() {
        let (_tmp, real, root) = project();
        assert_eq!(root.read(SKILL, 8), Err(NOT_FOUND));
        assert_eq!(listing(&real), Vec::<String>::new());
        fs::create_dir(real.join(".claude")).unwrap();
        assert_eq!(root.read(SKILL, 8), Err(NOT_FOUND));
        assert_eq!(listing(&real.join(".claude")), Vec::<String>::new());
    }

    #[test]
    fn neg_read_refuses_a_link_in_every_part() {
        for part in [".claude", ".claude/skills", ".claude/skills/a"] {
            for inside in [true, false] {
                let (_tmp, real, root) = project();
                let outside = TempDir::new().unwrap();
                put(&real, SKILL, b"x");
                // The folder is put aside; the link leads to it, or to one outside the project
                // that holds the same file.
                fs::rename(real.join(part), real.join("moved")).unwrap();
                let rest = &SKILL[part.len() + 1..];
                put(outside.path(), rest, b"OUTSIDE");
                let target = if inside {
                    real.join("moved")
                } else {
                    outside.path().to_path_buf()
                };
                folder_link(&target, &real.join(part));
                assert_eq!(
                    root.read(SKILL, 8),
                    Err(FsError::Link),
                    "{part} inside: {inside}"
                );
            }
        }
        let (_tmp, real, root) = project();
        let outside = outside_skills();
        for target in [real.join("other"), outside.path().join("a/SKILL.md")] {
            put(&real, "other", b"y");
            fs::create_dir_all(real.join(".claude/skills/a")).unwrap();
            link_to_file(&target, &real.join(SKILL));
            assert_eq!(root.read(SKILL, 8), Err(FsError::Link), "{target:?}");
            fs::remove_file(real.join(SKILL)).unwrap();
        }
    }

    #[test]
    fn neg_read_refuses_a_hard_link_a_fifo_a_folder_and_a_file_over_the_bound() {
        let (_tmp, real, root) = project();
        put(&real, "d/first", b"abc");
        fs::hard_link(real.join("d/first"), real.join("d/second")).unwrap();
        assert_eq!(root.read("d/second", 8), Err(FsError::NotRegular));
        assert_eq!(root.read("d", 8), Err(FsError::NotRegular));
        #[cfg(unix)]
        {
            make_fifo(&real.join("fifo"));
            // An open that blocks fails the test instead of hanging it.
            let (done, answer) = std::sync::mpsc::channel();
            let reader = root.clone();
            std::thread::spawn(move || done.send(reader.read("fifo", 8)));
            assert_eq!(
                answer.recv_timeout(std::time::Duration::from_secs(5)),
                Ok(Err(FsError::NotRegular))
            );
        }
        put(&real, "big", b"abc");
        assert_eq!(root.read("big", 3), Ok(b"abc".to_vec()));
        assert_eq!(root.read("big", 2), Err(FsError::TooLarge));
        assert_eq!(root.read("big/below", 8), Err(FsError::NotADir));
    }

    #[cfg(unix)]
    #[test]
    fn neg_read_refuses_a_folder_others_can_write_to() {
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"x");
        super::chmod(&real.join(".claude"), 0o777);
        assert_eq!(root.read(SKILL, 8), Err(FsError::LooseMode));
        assert_eq!(root.list(".claude/skills", 8), Err(FsError::LooseMode));
    }

    #[test]
    fn neg_read_refuses_bad_names() {
        let (_tmp, _real, root) = project();
        for rel in ["", "/a", "../a", "a/../b", "a//b", "a\\b"] {
            assert_eq!(root.read(rel, 8), Err(FsError::BadName), "{rel:?}");
            assert_eq!(root.list(rel, 8), Err(FsError::BadName), "{rel:?}");
        }
    }

    #[test]
    fn pos_read_head_gives_the_first_bytes_of_a_file_of_any_size() {
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"abcdef");
        assert_eq!(root.read_head(SKILL, 4), Ok(b"abcd".to_vec()));
        assert_eq!(root.read_head(SKILL, 6), Ok(b"abcdef".to_vec()));
        assert_eq!(root.read_head(SKILL, 100), Ok(b"abcdef".to_vec()));
        assert_eq!(root.read_head(SKILL, 0), Ok(Vec::new()));
        // Over the bound of `read`, which refuses it whole.
        assert_eq!(root.read(SKILL, 4), Err(FsError::TooLarge));
    }

    #[test]
    fn neg_read_head_refuses_a_link_and_a_folder_swapped_after_the_open() {
        let outside = outside_skills();
        let (_tmp, real, root) = project();
        put(&real, "other", b"y");
        fs::create_dir_all(real.join(".claude/skills/a")).unwrap();
        link_to_file(&real.join("other"), &real.join(SKILL));
        assert_eq!(root.read_head(SKILL, 8), Err(FsError::Link));

        let (_tmp, real, root) = project();
        put(&real, SKILL, b"own");
        let after = || {
            swap_skills(&real, outside.path());
        };
        let got = root.read_head_inner(SKILL, 16, &|| {}, &after, &|| {});
        if cfg!(unix) {
            assert_eq!(got, Err(FsError::Link));
        } else {
            assert!(
                matches!(got, Err(FsError::Link | FsError::Escaped)) || got == Ok(b"own".to_vec()),
                "{got:?}"
            );
        }
    }

    #[test]
    fn neg_a_folder_swapped_for_a_link_during_a_read_gives_nothing() {
        let outside = outside_skills();

        // Swapped before the open and still there at the check.
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"own");
        let before = || {
            swap_skills(&real, outside.path());
        };
        assert_eq!(
            root.read_inner(SKILL, 16, &before, &|| {}, &|| {}),
            Err(FsError::Link)
        );

        // Swapped after the open: the open file is the project's own.
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"own");
        let after = || {
            swap_skills(&real, outside.path());
        };
        let got = root.read_inner(SKILL, 16, &|| {}, &after, &|| {});
        if cfg!(unix) {
            assert_eq!(got, Err(FsError::Link));
        } else {
            assert!(
                matches!(got, Err(FsError::Link | FsError::Escaped)) || got == Ok(b"own".to_vec()),
                "{got:?}"
            );
        }

        // Swapped after the open and back before the check.
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"own");
        let after = || {
            if swap_skills(&real, outside.path()) {
                restore_skills(&real);
            }
        };
        assert_eq!(
            root.read_inner(SKILL, 16, &|| {}, &after, &|| {}),
            Ok(b"own".to_vec())
        );
    }

    #[test]
    fn neg_a_swap_before_the_open_that_is_put_back_is_escaped() {
        let outside = outside_skills();
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"own");
        let before = || {
            swap_skills(&real, outside.path());
        };
        let after = || restore_skills(&real);
        assert_eq!(
            root.read_inner(SKILL, 16, &before, &after, &|| {}),
            Err(FsError::Escaped)
        );
    }

    /// The outside file then has the identity of the path too, and a second name.
    #[cfg(unix)]
    #[test]
    fn neg_a_swap_put_back_with_a_hard_link_of_the_outside_file_is_escaped() {
        let outside = outside_skills();
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"own");
        let before = || {
            swap_skills(&real, outside.path());
        };
        let after = || {
            restore_skills(&real);
            fs::remove_file(real.join(SKILL)).unwrap();
            fs::hard_link(outside.path().join("a/SKILL.md"), real.join(SKILL)).unwrap();
        };
        assert_eq!(
            root.read_inner(SKILL, 16, &before, &after, &|| {}),
            Err(FsError::Escaped)
        );
    }

    #[cfg(unix)]
    #[test]
    fn neg_a_file_replaced_or_removed_during_a_read_gives_nothing() {
        let (_tmp, real, root) = project();
        put(&real, "f", b"old");
        let replace = || {
            put(&real, "new", b"new");
            fs::rename(real.join("new"), real.join("f")).unwrap();
        };
        assert_eq!(
            root.read_inner("f", 8, &|| {}, &replace, &|| {}),
            Err(FsError::Escaped)
        );
        let remove = || fs::remove_file(real.join("f")).unwrap();
        assert_eq!(
            root.read_inner("f", 8, &|| {}, &remove, &|| {}),
            Err(NOT_FOUND)
        );
    }

    /// The path's identity and its link count must come from one look: here the second name is
    /// gone again right after it.
    #[cfg(unix)]
    #[test]
    fn neg_a_hard_link_removed_after_the_look_at_the_path_is_escaped() {
        let outside = outside_skills();
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"own");
        let before = || {
            swap_skills(&real, outside.path());
        };
        let after = || {
            restore_skills(&real);
            fs::remove_file(real.join(SKILL)).unwrap();
            fs::hard_link(outside.path().join("a/SKILL.md"), real.join(SKILL)).unwrap();
        };
        let unlink = || fs::remove_file(real.join(SKILL)).unwrap();
        assert_eq!(
            root.read_inner(SKILL, 16, &before, &after, &unlink),
            Err(FsError::Escaped)
        );
    }

    fn names(entries: &[(String, NodeKind)]) -> Vec<(&str, NodeKind)> {
        entries
            .iter()
            .map(|(name, kind)| (name.as_str(), *kind))
            .collect()
    }

    #[test]
    fn pos_list_names_files_and_folders_in_order() {
        let (_tmp, real, root) = project();
        put(&real, "d/c.md", b"x");
        for folder in ["d/b", "d/a"] {
            fs::create_dir(real.join(folder)).unwrap();
        }
        folder_link(&real.join("d/a"), &real.join("d/link"));
        let all = [
            ("a", NodeKind::Folder),
            ("b", NodeKind::Folder),
            ("c.md", NodeKind::File),
            ("link", NodeKind::Other),
        ];
        assert_eq!(names(&root.list("d", 8).unwrap()), all);
        assert_eq!(names(&root.list("d", 2).unwrap()), all[..2]);
        assert_eq!(root.list("d/b", 8), Ok(Vec::new()));
    }

    #[test]
    fn neg_list_refuses_a_linked_or_missing_folder() {
        let (_tmp, real, root) = project();
        let outside = outside_skills();
        folder_link(outside.path(), &real.join("linked"));
        put(&real, "file", b"x");
        assert_eq!(root.list("linked", 8), Err(FsError::Link));
        assert_eq!(root.list("linked/a", 8), Err(FsError::Link));
        assert_eq!(root.list("file", 8), Err(FsError::NotADir));
        assert_eq!(root.list("missing", 8), Err(NOT_FOUND));
        assert_eq!(listing(&real), ["file", "linked"]);
    }

    #[test]
    fn neg_list_reads_no_more_entries_than_its_bound() {
        assert_eq!(LIST_READ_MAX, 10_000);
        let (_tmp, real, root) = project();
        for name in ["d/a", "d/b", "d/c"] {
            put(&real, name, b"x");
        }
        let under = root.list_inner("d", 8, 2, &|| {}, &|| {}).unwrap();
        assert_eq!(under.len(), 2);
        let all = root.list_inner("d", 8, 3, &|| {}, &|| {}).unwrap();
        assert_eq!(
            names(&all),
            [
                ("a", NodeKind::File),
                ("b", NodeKind::File),
                ("c", NodeKind::File)
            ]
        );
    }

    #[test]
    fn neg_a_folder_swapped_during_a_listing_gives_nothing() {
        let outside = outside_skills();
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"own");
        let link = || {
            swap_skills(&real, outside.path());
        };
        assert_eq!(
            root.list_inner(".claude/skills", 8, LIST_READ_MAX, &|| {}, &link),
            Err(FsError::Link)
        );
        restore_skills(&real);
        // Another real folder under the same name.
        let other = || {
            fs::rename(
                real.join(".claude/skills"),
                real.join(".claude/skills-away"),
            )
            .unwrap();
            fs::create_dir(real.join(".claude/skills")).unwrap();
        };
        assert_eq!(
            root.list_inner(".claude/skills", 8, LIST_READ_MAX, &|| {}, &other),
            Err(FsError::Escaped)
        );
    }

    /// The folder asked for is then the same one at both looks at it, through the link: only the
    /// second walk sees that its parent is one.
    #[test]
    fn neg_a_parent_that_becomes_a_link_and_stays_one_is_refused_by_a_listing() {
        let outside = outside_skills();
        let (_tmp, real, root) = project();
        put(&real, SKILL, b"own");
        let link = || {
            swap_skills(&real, outside.path());
        };
        assert_eq!(
            root.list_inner(".claude/skills/a", 8, LIST_READ_MAX, &link, &|| {}),
            Err(FsError::Link)
        );
    }
}
