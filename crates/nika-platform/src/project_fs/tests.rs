//! Tests of the writes into a project: what is written, what is refused and what happens when a
//! folder is swapped for a link in the middle of a write.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{NewFile, ProjectRoot, is_below, replace_with_retry};
use crate::paths::real_path;
use crate::private_fs::FsError;
use crate::private_fs::tests::{link_to_dir, link_to_file, me, not_me};
use crate::testing::TempDir;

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

#[cfg(unix)]
#[test]
fn neg_verify_inside_refuses_and_unlinks_escapes() {
    let (_tmp, real, root) = project();
    let outside = TempDir::new().unwrap();
    let out = real_path(outside.path()).unwrap();
    for name in ["landed", "elsewhere"] {
        fs::write(out.join(name), b"x").unwrap();
    }
    fs::write(out.join("secret"), b"SECRET").unwrap();

    link_to_dir(&out, &real.join("swapped"));
    let through = real.join("swapped/landed");
    assert_eq!(root.verify_inside(&through), Err(FsError::Escaped));
    assert!(!out.join("landed").exists());

    link_to_file(&out.join("secret"), &real.join("link.md"));
    assert_eq!(
        root.verify_inside(&real.join("link.md")),
        Err(FsError::Escaped)
    );
    assert!(fs::symlink_metadata(real.join("link.md")).is_err());
    assert_eq!(fs::read(out.join("secret")).unwrap(), b"SECRET");

    assert_eq!(
        root.verify_inside(&out.join("elsewhere")),
        Err(FsError::Escaped)
    );
    assert!(!out.join("elsewhere").exists());
}

#[test]
fn pos_verify_inside_passes_a_file_below_the_root() {
    let (_tmp, real, root) = project();
    let target = root.write("rules/a.md", b"x", NewFile::Shared).unwrap();
    fs::write(real.join("top.md"), b"y").unwrap();
    for path in [target, real.join("top.md")] {
        assert_eq!(root.verify_inside(&path), Ok(()));
        assert!(path.exists());
    }
}

/// What `replace_with_retry` returns and how long it slept, for the attempts' results.
fn retried(results: &[Result<(), u32>]) -> (Result<(), u32>, Vec<Duration>) {
    let mut left = results.iter();
    let slept = RefCell::new(Vec::new());
    let got = replace_with_retry(
        &mut || *left.next().expect("no more attempts expected"),
        &mut |pause| slept.borrow_mut().push(pause),
    );
    assert_eq!(left.next(), None, "every result is used");
    (got, slept.into_inner())
}

#[test]
fn pos_replace_with_retry_retries_sharing_violations() {
    let pause = Duration::from_millis(50);
    for results in [
        [Err(32), Err(32), Ok(())],
        [Err(5), Err(5), Ok(())],
        [Err(32), Err(5), Ok(())],
    ] {
        assert_eq!(
            retried(&results),
            (Ok(()), vec![pause, pause]),
            "{results:?}"
        );
    }
}

#[test]
fn neg_replace_with_retry_gives_up() {
    let pause = Duration::from_millis(50);
    assert_eq!(retried(&[Err(32); 4]), (Err(32), vec![pause; 3]));
    assert_eq!(retried(&[Err(5); 4]), (Err(5), vec![pause; 3]));
    assert_eq!(retried(&[Err(3)]), (Err(3), vec![]));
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

/// What the retry counts on: a file someone holds open without sharing gives the plain code 32.
#[cfg(windows)]
#[test]
fn neg_a_held_temp_file_makes_the_rename_fail_with_a_sharing_violation() {
    use std::os::windows::fs::OpenOptionsExt;

    let tmp = TempDir::new().unwrap();
    let from = tmp.path().join("from");
    fs::write(&from, b"x").unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&from)
        .unwrap();
    let error = crate::private_fs::replace(&from, &tmp.path().join("to")).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(32));
    drop(held);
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

    /// The target is held with no sharing when the write starts and let go about 60 ms later,
    /// inside the three pauses of the rename.
    #[test]
    fn pos_write_waits_for_a_target_that_is_held_for_a_moment() {
        let (_tmp, real, root) = project();
        let target = real.join("f");
        fs::write(&target, b"old").unwrap();
        let (held, is_held) = mpsc::channel();
        let holder = thread::spawn({
            let target = target.clone();
            move || {
                let file = fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(target)
                    .unwrap();
                held.send(()).unwrap();
                thread::sleep(Duration::from_millis(60));
                drop(file);
            }
        });
        is_held.recv().unwrap();
        let got = root.write("f", b"new", NewFile::Shared);
        holder.join().unwrap();
        assert_eq!(got, Ok(target.clone()));
        assert_eq!(fs::read(&target).unwrap(), b"new");
    }
}
