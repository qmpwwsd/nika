//! Tests of the private folder and file operations. Links run on both OSes. Modes, FIFOs, sockets
//! and hard links are Unix-only and are marked; the DACL tests are Windows-only and read the
//! folder's and the file's DACL back (`dacl`). The Windows build runs its share in CI.

#[cfg(windows)]
pub(crate) mod dacl;

use std::cell::RefCell;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::mpsc;
use std::time::Duration;

use super::{
    FsError, create_temp_file, ensure_private_dir, ensure_top_folders, file_identity,
    open_private_append, read_bounded, read_private_bounded, replace_with_retry,
    write_private_atomic, write_via_temp,
};
use crate::paths::Paths;
use crate::testing::TempDir;
#[cfg(windows)]
use crate::testing::windows::make_junction;
use crate::user::{Owner, current_owner};

/// The current user.
pub(crate) fn me() -> Owner {
    current_owner().unwrap()
}

/// An owner that is not the current user.
pub(crate) fn not_me() -> Owner {
    match me() {
        Owner::Uid(uid) => Owner::Uid(uid.wrapping_add(1)),
        Owner::Sid(_) => Owner::Sid("S-1-5-21-1111111111-1111111111-1111111111-1001".to_owned()),
    }
}

/// The names in `dir`, sorted.
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

/// Makes a folder with exactly `mode`, whatever the umask says.
#[cfg(unix)]
fn make_dir_with_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
pub(crate) fn make_fifo(path: &Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

/// Fails the test because a link could not be made. Never a reason to skip: a test that skips
/// its link would pass without checking anything.
fn link_failed(link: &Path, error: &io::Error) -> ! {
    panic!(
        "cannot make a link at {link:?}: {error}. Windows needs the right to create symbolic \
         links (an elevated shell or developer mode); CI runners have it."
    );
}

/// Makes `link`, a link that leads to the file `target`, which need not exist.
pub(crate) fn link_to_file(target: &Path, link: &Path) {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    made.unwrap_or_else(|e| link_failed(link, &e));
}

/// Makes `link`, a link that leads to the folder `target`, which need not exist.
pub(crate) fn link_to_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_dir(target, link);
    made.unwrap_or_else(|e| link_failed(link, &e));
}

/// Makes a folder that is not private: mode 0755 on Unix, the DACL it inherits on Windows.
fn make_loose_dir(path: &Path) {
    #[cfg(unix)]
    make_dir_with_mode(path, 0o755);
    #[cfg(windows)]
    fs::create_dir(path).unwrap();
}

/// The folder is still as [`make_loose_dir`] made it: nothing changed it.
fn assert_still_loose(path: &Path) {
    #[cfg(unix)]
    assert_eq!(mode_of(path), 0o755);
    #[cfg(windows)]
    assert!(!dacl::dacl_of(path).unwrap().protected);
}

/// The SID of the current user.
#[cfg(windows)]
fn my_sid() -> String {
    let Owner::Sid(sid) = me() else {
        panic!("the current owner is not a SID");
    };
    sid
}

/// The folder's DACL is what a private folder has: protected, with one allow entry that gives the
/// user everything and is inherited by the files and folders made in it.
#[cfg(windows)]
fn assert_user_only_dir(dir: &Path) {
    let want = dacl::Dacl {
        protected: true,
        aces: vec![dacl::Ace {
            allow: true,
            sid: my_sid(),
            mask: dacl::FULL_CONTROL,
            flags: dacl::CONTAINER_INHERIT | dacl::OBJECT_INHERIT,
        }],
    };
    assert_eq!(dacl::dacl_of(dir).unwrap(), want);
}

// --- FsError -----------------------------------------------------------------------------------

#[test]
fn pos_fs_error_converts_from_io_and_displays() {
    let e = FsError::from(io::Error::from(io::ErrorKind::NotFound));
    assert_eq!(e, FsError::Io(io::ErrorKind::NotFound));
    for each in [
        FsError::Link,
        FsError::ForeignOwner,
        FsError::NotADir,
        FsError::NotRegular,
        FsError::TooLarge,
        FsError::Exists,
        e,
    ] {
        assert_ne!(each.to_string(), "");
    }
}

// --- ensure_private_dir ------------------------------------------------------------------------

#[test]
fn pos_dir_is_created_0700() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("a").join("b");
    ensure_private_dir(&dir, &me()).unwrap();
    assert!(dir.is_dir());
    #[cfg(unix)]
    {
        assert_eq!(mode_of(&dir), 0o700);
        assert_eq!(mode_of(&tmp.path().join("a")), 0o700);
    }
    #[cfg(windows)]
    assert_user_only_dir(&dir);
    // A second call finds it ready and changes nothing.
    ensure_private_dir(&dir, &me()).unwrap();
    #[cfg(windows)]
    assert_user_only_dir(&dir);
}

#[cfg(windows)]
#[test]
fn pos_own_dir_with_an_inherited_dacl_is_made_user_only() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    fs::create_dir(&dir).unwrap();
    // A new folder takes its parent's entries and is not protected, so what follows is a change.
    assert!(!dacl::dacl_of(&dir).unwrap().protected);
    ensure_private_dir(&dir, &me()).unwrap();
    assert_user_only_dir(&dir);
}

#[cfg(windows)]
#[test]
fn pos_a_written_file_gets_only_the_inherited_user_entry() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    ensure_private_dir(&dir, &me()).unwrap();
    // The first write makes the file, the second replaces it: both must end with the same DACL.
    for content in [&b"one"[..], &b"two"[..]] {
        write_private_atomic(&dir, "host.json", content, &me()).unwrap();
        let got = dacl::dacl_of(&dir.join("host.json")).unwrap();
        assert!(!got.protected, "the file takes its entries from the folder");
        assert_eq!(got.aces.len(), 1, "{got:?}");
        let ace = &got.aces[0];
        assert!(ace.allow, "{got:?}");
        assert_eq!(ace.sid, my_sid());
        assert_eq!(ace.mask, dacl::FULL_CONTROL);
        assert_ne!(ace.flags & dacl::INHERITED, 0, "{got:?}");
    }
    assert_eq!(names_in(&dir), ["host.json"]);
    // The folder keeps its own DACL through the writes.
    assert_user_only_dir(&dir);
}

#[cfg(unix)]
#[test]
fn pos_own_dir_with_loose_mode_is_tightened_to_0700() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    make_dir_with_mode(&dir, 0o777);
    assert_eq!(mode_of(&dir), 0o777);
    ensure_private_dir(&dir, &me()).unwrap();
    assert_eq!(mode_of(&dir), 0o700);
}

#[test]
fn neg_dir_is_a_symlink() {
    let tmp = TempDir::new().unwrap();
    let real = tmp.path().join("real");
    make_loose_dir(&real);
    let link = tmp.path().join("link");
    link_to_dir(&real, &link);
    assert_eq!(ensure_private_dir(&link, &me()), Err(FsError::Link));
    // Nothing was changed through the link.
    assert_still_loose(&real);
    // A link that leads nowhere is refused the same way.
    let dangling = tmp.path().join("dangling");
    link_to_dir(&tmp.path().join("nowhere"), &dangling);
    assert_eq!(ensure_private_dir(&dangling, &me()), Err(FsError::Link));
    assert!(!tmp.path().join("nowhere").exists());
}

#[test]
fn neg_dir_of_another_owner() {
    let tmp = TempDir::new().unwrap();
    let d = tmp.path().join("d");
    fs::create_dir(&d).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert_eq!(
        ensure_private_dir(&d, &not_me()),
        Err(FsError::ForeignOwner)
    );
    // A folder that is not ours is never touched.
    #[cfg(unix)]
    assert_eq!(mode_of(&d), 0o755);
}

#[test]
fn neg_regular_file_where_the_dir_should_be() {
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("f");
    fs::write(&file, b"x").unwrap();
    assert_eq!(ensure_private_dir(&file, &me()), Err(FsError::NotADir));
    assert_eq!(fs::read(&file).unwrap(), b"x");
    // A file in the middle of the path cannot be made a folder either.
    let below = file.join("child");
    assert!(matches!(
        ensure_private_dir(&below, &me()),
        Err(FsError::Io(_))
    ));
}

// --- ensure_top_folders ------------------------------------------------------------------------

/// Folders below `root`: the config folder is `<root>/c/nika`, the state folder `<root>/s/nika`.
fn top_folders(root: &Path) -> Paths {
    let state = root.join("s").join("nika");
    Paths {
        config: root.join("c").join("nika"),
        run: state.join("run"),
        state,
    }
}

#[cfg(unix)]
#[test]
fn pos_top_folders_are_made_0700() {
    let tmp = TempDir::new().unwrap();
    let paths = top_folders(tmp.path());
    fs::create_dir(tmp.path().join("s")).unwrap();
    make_dir_with_mode(&paths.state, 0o755);
    ensure_top_folders(&paths, &me()).unwrap();
    assert_eq!(mode_of(&paths.config), 0o700);
    assert_eq!(mode_of(&paths.state), 0o700);
}

#[cfg(windows)]
#[test]
fn pos_top_folders_get_a_user_only_dacl() {
    let tmp = TempDir::new().unwrap();
    let paths = top_folders(tmp.path());
    ensure_top_folders(&paths, &me()).unwrap();
    assert_user_only_dir(&paths.config);
    assert_user_only_dir(&paths.state);
}

#[test]
fn neg_a_linked_config_folder_is_refused_and_nothing_is_made_behind_it() {
    let tmp = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let paths = top_folders(tmp.path());
    fs::create_dir(tmp.path().join("c")).unwrap();
    #[cfg(unix)]
    link_to_dir(outside.path(), &paths.config);
    #[cfg(windows)]
    make_junction(&paths.config, outside.path()).unwrap();
    assert_eq!(ensure_top_folders(&paths, &me()), Err(FsError::Link));
    assert_eq!(names_in(outside.path()), Vec::<String>::new());
    assert!(!paths.state.exists());
}

/// The config folder comes first: a refused state folder is found after it was made.
#[test]
fn neg_a_linked_state_folder_is_refused_after_the_config_folder_was_made() {
    let tmp = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let paths = top_folders(tmp.path());
    fs::create_dir(tmp.path().join("s")).unwrap();
    #[cfg(unix)]
    link_to_dir(outside.path(), &paths.state);
    #[cfg(windows)]
    make_junction(&paths.state, outside.path()).unwrap();
    assert_eq!(ensure_top_folders(&paths, &me()), Err(FsError::Link));
    assert!(paths.config.is_dir());
    assert_eq!(names_in(outside.path()), Vec::<String>::new());
}

/// Each of `paths` has one folder Windows would read as another path: it is refused and neither
/// folder is made.
#[cfg(windows)]
fn assert_refused_as_bad_names(root: &Path, bad: &Path) {
    let good = top_folders(root);
    for paths in [
        Paths {
            config: bad.to_path_buf(),
            ..good.clone()
        },
        Paths {
            state: bad.to_path_buf(),
            ..good.clone()
        },
    ] {
        assert_eq!(ensure_top_folders(&paths, &me()), Err(FsError::BadName));
        assert_eq!(names_in(root), Vec::<String>::new(), "{}", bad.display());
    }
}

#[cfg(windows)]
#[test]
fn neg_a_top_folder_with_a_parent_part_is_refused() {
    let tmp = TempDir::new().unwrap();
    let bad = tmp.path().join("p").join("..").join("nika");
    assert_refused_as_bad_names(tmp.path(), &bad);
}

#[cfg(windows)]
#[test]
fn neg_a_top_folder_on_a_network_path_is_refused() {
    let tmp = TempDir::new().unwrap();
    assert_refused_as_bad_names(tmp.path(), Path::new(r"\\localhost\share\nika"));
}

// --- write_private_atomic ----------------------------------------------------------------------

#[test]
fn pos_atomic_write_is_0600_and_leaves_no_temp_file() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    write_private_atomic(dir, "host.json", b"one", &me()).unwrap();
    assert_eq!(fs::read(dir.join("host.json")).unwrap(), b"one");
    #[cfg(unix)]
    assert_eq!(mode_of(&dir.join("host.json")), 0o600);
    // A second write replaces the content as a whole.
    write_private_atomic(dir, "host.json", b"second, longer", &me()).unwrap();
    assert_eq!(fs::read(dir.join("host.json")).unwrap(), b"second, longer");
    assert_eq!(names_in(dir), ["host.json"]);
}

#[cfg(unix)]
#[test]
fn pos_atomic_write_over_a_loose_own_file_gives_0600() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("loose");
    fs::write(&file, b"old").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    write_private_atomic(tmp.path(), "loose", b"new", &me()).unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"new");
    assert_eq!(mode_of(&file), 0o600);
}

#[test]
fn neg_atomic_write_onto_a_directory() {
    let tmp = TempDir::new().unwrap();
    fs::create_dir(tmp.path().join("d")).unwrap();
    let got = write_private_atomic(tmp.path(), "d", b"x", &me());
    assert_eq!(got, Err(FsError::NotRegular));
    assert_eq!(names_in(tmp.path()), ["d"]);
}

#[test]
fn neg_atomic_write_refuses_names_that_are_not_one_plain_component() {
    let tmp = TempDir::new().unwrap();
    let mut names = vec!["", ".", "..", "a/b", "/abs", "a/", "../x", "./x", "a\0b"];
    if cfg!(windows) {
        names.extend(["a\\b", "a:b", "C:x"]);
    }
    for name in names {
        let got = write_private_atomic(tmp.path(), name, b"x", &me());
        assert_eq!(
            got,
            Err(FsError::Io(io::ErrorKind::InvalidInput)),
            "name {name:?}"
        );
    }
    assert_eq!(names_in(tmp.path()), Vec::<String>::new());
}

#[test]
fn neg_atomic_write_onto_a_symlink() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("real"), b"keep").unwrap();
    link_to_file(&tmp.path().join("real"), &tmp.path().join("t"));
    let got = write_private_atomic(tmp.path(), "t", b"x", &me());
    assert_eq!(got, Err(FsError::Link));
    assert_eq!(fs::read(tmp.path().join("real")).unwrap(), b"keep");
    assert_eq!(names_in(tmp.path()), ["real", "t"]);
}

#[cfg(unix)]
#[test]
fn neg_atomic_write_onto_a_file_with_two_links() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("a"), b"keep").unwrap();
    fs::hard_link(tmp.path().join("a"), tmp.path().join("b")).unwrap();
    let got = write_private_atomic(tmp.path(), "a", b"x", &me());
    assert_eq!(got, Err(FsError::NotRegular));
    assert_eq!(fs::read(tmp.path().join("b")).unwrap(), b"keep");
    assert_eq!(names_in(tmp.path()), ["a", "b"]);
}

#[cfg(unix)]
#[test]
fn neg_existing_target_of_another_owner() {
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("f");
    fs::write(&file, b"x").unwrap();
    assert_eq!(super::sys::check_target(&file, &me()), Ok(()));
    assert_eq!(
        super::sys::check_target(&file, &not_me()),
        Err(FsError::ForeignOwner)
    );
}

#[test]
fn neg_atomic_write_into_a_dir_of_another_owner() {
    let tmp = TempDir::new().unwrap();
    let got = write_private_atomic(tmp.path(), "f", b"x", &not_me());
    assert_eq!(got, Err(FsError::ForeignOwner));
    assert_eq!(names_in(tmp.path()), Vec::<String>::new());
}

#[test]
fn neg_atomic_write_into_a_symlinked_dir() {
    let tmp = TempDir::new().unwrap();
    let real = tmp.path().join("real");
    fs::create_dir(&real).unwrap();
    let link = tmp.path().join("link");
    link_to_dir(&real, &link);
    let got = write_private_atomic(&link, "f", b"x", &me());
    assert_eq!(got, Err(FsError::Link));
    assert_eq!(names_in(&real), Vec::<String>::new());
}

#[test]
fn neg_atomic_write_into_a_missing_dir() {
    let tmp = TempDir::new().unwrap();
    let got = write_private_atomic(&tmp.path().join("nope"), "f", b"x", &me());
    assert_eq!(got, Err(FsError::Io(io::ErrorKind::NotFound)));
}

// --- the temp file -----------------------------------------------------------------------------

/// A suffix source that gives each value of `values` once, then fails the test.
fn suffixes(values: &[u64]) -> impl FnMut() -> io::Result<u64> + use<> {
    let mut rest: Vec<u64> = values.iter().rev().copied().collect();
    move || Ok(rest.pop().unwrap())
}

#[test]
fn pos_temp_file_is_named_dot_name_16_hex_tmp() {
    let tmp = TempDir::new().unwrap();
    let (path, _file) = create_temp_file(tmp.path(), "host.json", suffixes(&[0xab])).unwrap();
    assert_eq!(path.file_name().unwrap(), ".host.json.00000000000000ab.tmp");
    assert!(path.exists());
}

#[test]
fn pos_temp_name_taken_once_is_tried_again() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join(".n.0000000000000007.tmp"), b"planted").unwrap();
    let (path, _file) = create_temp_file(tmp.path(), "n", suffixes(&[7, 8])).unwrap();
    assert_eq!(path.file_name().unwrap(), ".n.0000000000000008.tmp");
    let planted = fs::read(tmp.path().join(".n.0000000000000007.tmp")).unwrap();
    assert_eq!(planted, b"planted");
}

#[test]
fn neg_temp_name_taken_every_time_gives_exists() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join(".n.0000000000000007.tmp"), b"planted").unwrap();
    let got = create_temp_file(tmp.path(), "n", suffixes(&[7; 64]));
    assert!(matches!(got, Err(FsError::Exists)));
    assert_eq!(
        fs::read(tmp.path().join(".n.0000000000000007.tmp")).unwrap(),
        b"planted"
    );
}

#[cfg(unix)]
#[test]
fn neg_temp_name_planted_as_a_symlink_is_not_followed() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("victim"), b"keep").unwrap();
    std::os::unix::fs::symlink(
        tmp.path().join("victim"),
        tmp.path().join(".n.0000000000000007.tmp"),
    )
    .unwrap();
    let got = create_temp_file(tmp.path(), "n", suffixes(&[7; 64]));
    assert!(matches!(got, Err(FsError::Exists)));
    assert_eq!(fs::read(tmp.path().join("victim")).unwrap(), b"keep");
}

#[test]
fn neg_a_failing_suffix_source_is_an_io_error() {
    let tmp = TempDir::new().unwrap();
    let got = create_temp_file(tmp.path(), "n", || {
        Err(io::Error::other("no random source"))
    });
    assert!(matches!(got, Err(FsError::Io(io::ErrorKind::Other))));
    assert_eq!(names_in(tmp.path()), Vec::<String>::new());
}

#[test]
fn pos_a_successful_temp_write_leaves_only_the_target() {
    let tmp = TempDir::new().unwrap();
    let dir = super::sys::open_private_dir(tmp.path(), &me()).unwrap();
    write_via_temp(tmp.path(), "f", b"x", &dir, suffixes(&[0xab])).unwrap();
    assert_eq!(fs::read(tmp.path().join("f")).unwrap(), b"x");
    assert_eq!(names_in(tmp.path()), ["f"]);
}

#[test]
fn neg_a_failed_write_removes_its_temp_file() {
    let tmp = TempDir::new().unwrap();
    fs::create_dir(tmp.path().join("d")).unwrap();
    let dir = super::sys::open_private_dir(tmp.path(), &me()).unwrap();
    // The temp file is made and written, then the rename onto a folder fails.
    let got = write_via_temp(tmp.path(), "d", b"x", &dir, suffixes(&[0xab]));
    assert!(matches!(got, Err(FsError::Io(_))), "{got:?}");
    assert_eq!(names_in(tmp.path()), ["d"]);
}

// --- read_private_bounded ----------------------------------------------------------------------

fn read_via(path: &Path, max: u64) -> Result<Vec<u8>, FsError> {
    read_private_bounded(path, max, &me())
}

#[test]
fn pos_bounded_read() {
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("f");
    fs::write(&file, b"abcd").unwrap();
    assert_eq!(read_via(&file, 4).unwrap(), b"abcd");
    assert_eq!(read_via(&file, 1 << 20).unwrap(), b"abcd");
    assert_eq!(read_via(&file, u64::MAX).unwrap(), b"abcd");
    let empty = tmp.path().join("empty");
    fs::write(&empty, b"").unwrap();
    assert_eq!(read_via(&empty, 0).unwrap(), b"");
}

#[test]
fn neg_bounded_read_refuses_oversize() {
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("f");
    fs::write(&file, b"abcde").unwrap();
    assert_eq!(read_via(&file, 4), Err(FsError::TooLarge));
    assert_eq!(read_via(&file, 0), Err(FsError::TooLarge));
}

#[test]
fn neg_bounded_read_stops_a_source_that_grows_while_it_is_read() {
    // The size said 3 and the content never ends: at most max + 1 bytes are taken.
    assert_eq!(
        read_bounded(io::repeat(b'x'), 3, 10),
        Err(FsError::TooLarge)
    );
    // One byte over the bound is enough to refuse, whatever the size said.
    assert_eq!(
        read_bounded(&b"0123456789A"[..], 10, 10),
        Err(FsError::TooLarge)
    );
    assert_eq!(
        read_bounded(&b"0123456789"[..], 10, 10).unwrap(),
        b"0123456789"
    );
    // A bound at the top of the range does not overflow.
    assert_eq!(read_bounded(&b"ab"[..], 2, u64::MAX).unwrap(), b"ab");
}

#[test]
fn neg_bounded_read_gives_up_on_a_failing_source() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }
    }
    assert_eq!(
        read_bounded(Broken, 0, 10),
        Err(FsError::Io(io::ErrorKind::BrokenPipe))
    );
}

#[test]
fn neg_bounded_read_refuses_a_link() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("real"), b"secret").unwrap();
    let link = tmp.path().join("link");
    link_to_file(&tmp.path().join("real"), &link);
    assert_eq!(read_via(&link, 100), Err(FsError::Link));
    let dangling = tmp.path().join("dangling");
    link_to_file(&tmp.path().join("nowhere"), &dangling);
    assert_eq!(read_via(&dangling, 100), Err(FsError::Link));
    // A link to a folder is a link, not a folder.
    fs::create_dir(tmp.path().join("realdir")).unwrap();
    let dir_link = tmp.path().join("dirlink");
    link_to_dir(&tmp.path().join("realdir"), &dir_link);
    assert_eq!(read_via(&dir_link, 100), Err(FsError::Link));
}

#[cfg(unix)]
#[test]
fn neg_bounded_read_refuses_a_fifo_without_blocking() {
    let tmp = TempDir::new().unwrap();
    let fifo = tmp.path().join("fifo");
    make_fifo(&fifo);
    let (tx, rx) = mpsc::channel();
    // A read that blocks on the FIFO would never answer; the timeout turns that into a failure.
    std::thread::spawn(move || {
        let _ = tx.send(read_via(&fifo, 100));
    });
    let got = rx.recv_timeout(Duration::from_secs(10));
    assert_eq!(got, Ok(Err(FsError::NotRegular)));
}

#[test]
fn neg_bounded_read_refuses_a_directory() {
    let tmp = TempDir::new().unwrap();
    fs::create_dir(tmp.path().join("d")).unwrap();
    assert_eq!(
        read_via(&tmp.path().join("d"), 100),
        Err(FsError::NotRegular)
    );
}

#[test]
fn neg_bounded_read_of_a_file_of_another_owner() {
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("f");
    fs::write(&file, b"x").unwrap();
    assert_eq!(
        read_private_bounded(&file, 100, &not_me()),
        Err(FsError::ForeignOwner)
    );
}

#[test]
fn neg_bounded_read_of_a_missing_file() {
    let tmp = TempDir::new().unwrap();
    assert_eq!(
        read_via(&tmp.path().join("nope"), 100),
        Err(FsError::Io(io::ErrorKind::NotFound))
    );
}

// --- open_private_append -----------------------------------------------------------------------

/// Opens `path` to append and writes `bytes`.
fn append(path: &Path, bytes: &[u8]) -> Result<(), FsError> {
    open_private_append(path, &me())?.write_all(bytes)?;
    Ok(())
}

/// The error an open to append gives for `path`, if any.
fn open_to_append(path: &Path, owner: &Owner) -> Result<(), FsError> {
    open_private_append(path, owner).map(drop)
}

#[test]
fn pos_append_creates_a_private_file_and_appends_to_it() {
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("f");
    append(&file, b"one\n").unwrap();
    append(&file, b"two\n").unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"one\ntwo\n");
    #[cfg(unix)]
    assert_eq!(mode_of(&file), 0o600);
}

#[cfg(unix)]
#[test]
fn pos_append_tightens_a_loose_own_file_to_0600() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("f");
    fs::write(&file, b"old\n").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    append(&file, b"new\n").unwrap();
    assert_eq!(mode_of(&file), 0o600);
    assert_eq!(fs::read(&file).unwrap(), b"old\nnew\n");
}

#[test]
fn neg_append_onto_a_symlink_is_refused() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("real"), b"keep").unwrap();
    let link = tmp.path().join("link");
    link_to_file(&tmp.path().join("real"), &link);
    assert_eq!(open_to_append(&link, &me()), Err(FsError::Link));
    assert_eq!(fs::read(tmp.path().join("real")).unwrap(), b"keep");
    // A link that leads nowhere creates nothing there.
    let dangling = tmp.path().join("dangling");
    link_to_file(&tmp.path().join("nowhere"), &dangling);
    assert_eq!(open_to_append(&dangling, &me()), Err(FsError::Link));
    assert!(!tmp.path().join("nowhere").exists());
}

/// A second name for a file would let the appended lines land in that other file.
#[cfg(unix)]
#[test]
fn neg_append_onto_a_file_with_two_links_is_refused() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("a"), b"keep").unwrap();
    fs::hard_link(tmp.path().join("a"), tmp.path().join("b")).unwrap();
    assert_eq!(
        open_to_append(&tmp.path().join("b"), &me()),
        Err(FsError::NotRegular)
    );
    assert_eq!(fs::read(tmp.path().join("a")).unwrap(), b"keep");
}

#[test]
fn neg_append_onto_a_file_of_another_owner_is_refused() {
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("f");
    fs::write(&file, b"keep").unwrap();
    assert_eq!(open_to_append(&file, &not_me()), Err(FsError::ForeignOwner));
    assert_eq!(fs::read(&file).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn neg_append_onto_a_directory_is_refused() {
    let tmp = TempDir::new().unwrap();
    fs::create_dir(tmp.path().join("d")).unwrap();
    assert_eq!(
        open_to_append(&tmp.path().join("d"), &me()),
        Err(FsError::NotRegular)
    );
}

#[cfg(unix)]
#[test]
fn neg_append_onto_a_fifo_is_refused_without_blocking() {
    let tmp = TempDir::new().unwrap();
    let fifo = tmp.path().join("fifo");
    make_fifo(&fifo);
    let (tx, rx) = mpsc::channel();
    // An open that blocks on the FIFO would never answer; the timeout turns that into a failure.
    std::thread::spawn(move || {
        let _ = tx.send(open_to_append(&fifo, &me()));
    });
    let got = rx.recv_timeout(Duration::from_secs(10));
    assert_eq!(got, Ok(Err(FsError::NotRegular)));
}

// --- file_identity -----------------------------------------------------------------------------

#[test]
fn pos_file_identity_is_stable_and_differs_per_file() {
    let tmp = TempDir::new().unwrap();
    let (a, b): (PathBuf, PathBuf) = (tmp.path().join("a"), tmp.path().join("b"));
    fs::write(&a, b"1").unwrap();
    fs::write(&b, b"1").unwrap();
    let id = file_identity(&a).unwrap();
    assert_eq!(id, file_identity(&a).unwrap());
    assert_ne!(id, file_identity(&b).unwrap());
    // A folder has an identity too.
    assert_ne!(id, file_identity(tmp.path()).unwrap());
}

#[cfg(unix)]
#[test]
fn pos_file_identity_of_a_socket_file() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("s");
    let _listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    assert_eq!(file_identity(&path).unwrap(), file_identity(&path).unwrap());
}

#[test]
fn neg_file_identity_of_a_link_is_refused() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join("real"), b"1").unwrap();
    let link = tmp.path().join("link");
    link_to_file(&tmp.path().join("real"), &link);
    assert_eq!(file_identity(&link), Err(FsError::Link));
    // So is a link to a folder.
    fs::create_dir(tmp.path().join("realdir")).unwrap();
    let dir_link = tmp.path().join("dirlink");
    link_to_dir(&tmp.path().join("realdir"), &dir_link);
    assert_eq!(file_identity(&dir_link), Err(FsError::Link));
}

#[test]
fn neg_file_identity_of_a_missing_path() {
    let tmp = TempDir::new().unwrap();
    assert_eq!(
        file_identity(&tmp.path().join("nope")),
        Err(FsError::Io(io::ErrorKind::NotFound))
    );
}

/// A measurement for the safe writes: what a replace answers over a target another handle holds
/// with no sharing. It is printed past the test capture.
#[cfg(windows)]
#[test]
fn probe_replace_over_a_held_file() {
    use std::os::windows::fs::OpenOptionsExt;

    let tmp = TempDir::new().unwrap();
    let (target, new) = (tmp.path().join("target"), tmp.path().join("new"));
    fs::write(&target, b"old").unwrap();
    fs::write(&new, b"new").unwrap();
    let mut held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&target)
        .unwrap();
    let outcome = super::sys::replace(&new, &target);
    let word = match &outcome {
        Ok(()) => "ok".to_owned(),
        Err(e) => e
            .raw_os_error()
            .map_or_else(|| "none".to_owned(), |code| code.to_string()),
    };
    writeln!(io::stdout(), "probe movefile-held {word}").unwrap();
    if outcome.is_err() {
        // Read through the held handle: nobody else may open the target.
        let mut content = Vec::new();
        held.read_to_end(&mut content).unwrap();
        assert_eq!(content, b"old");
    }
}

// --- the rename retry ---------------------------------------------------------------------------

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
    let error = super::replace(&from, &tmp.path().join("to")).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(32));
    drop(held);
}

#[test]
fn pos_every_error_says_what_it_is() {
    for (error, text) in [
        (FsError::Link, "the path is a link"),
        (FsError::ForeignOwner, "the path belongs to another user"),
        (FsError::NotADir, "the path is not a folder"),
        (
            FsError::NotRegular,
            "the path is not a regular file with one link",
        ),
        (FsError::TooLarge, "the file is larger than allowed"),
        (FsError::Exists, "every name tried is taken"),
        (FsError::BadName, "bad name"),
        (FsError::LooseMode, "folder open to other users"),
        (FsError::Escaped, "path left the project"),
        (
            FsError::Io(io::ErrorKind::NotFound),
            "file system error: entity not found",
        ),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

/// The target is held with no sharing when the write starts and let go about 60 ms after the
/// write has named its temp file, inside the three pauses of the rename.
#[cfg(windows)]
#[test]
fn pos_a_private_write_waits_for_a_target_that_is_held_for_a_moment() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::mpsc;
    use std::thread;

    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("d");
    ensure_private_dir(&dir, &me()).unwrap();
    let target = dir.join("f");
    write_private_atomic(&dir, "f", b"old", &me()).unwrap();
    let dir_handle = super::sys::open_private_dir(&dir, &me()).unwrap();
    let (held, is_held) = mpsc::channel();
    let (named, is_named) = mpsc::channel();
    let holder = thread::spawn({
        let target = target.clone();
        move || {
            let file = fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(target)
                .unwrap();
            held.send(()).unwrap();
            is_named.recv().unwrap();
            thread::sleep(Duration::from_millis(60));
            drop(file);
        }
    });
    is_held.recv().unwrap();
    // The check of the target passes on a held file; only the rename has to wait.
    assert_eq!(super::sys::check_target(&target, &me()), Ok(()));
    let got = write_via_temp(&dir, "f", b"new", &dir_handle, || {
        named.send(()).unwrap();
        Ok(1)
    });
    holder.join().unwrap();
    assert_eq!(got, Ok(()));
    assert_eq!(fs::read(&target).unwrap(), b"new");
}
