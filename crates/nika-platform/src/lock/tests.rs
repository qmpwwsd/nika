//! Tests of the host lock. Unix-only cases (links, modes, hard links) are marked; the Windows
//! build runs the rest in CI.

use std::fs;
use std::io;

use super::FileLock;
use crate::private_fs::tests::{me, not_me};
use crate::private_fs::{FsError, file_identity};
use crate::testing::TempDir;

#[test]
fn pos_lock_then_second_try_is_none_then_free_after_drop() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("host.lock");
    let first = FileLock::try_acquire(&path, &me()).unwrap();
    assert!(first.is_some());
    // The lock is held: another try, in this process or another, finds it taken.
    assert!(FileLock::try_acquire(&path, &me()).unwrap().is_none());
    assert!(FileLock::try_acquire(&path, &me()).unwrap().is_none());
    drop(first);
    assert!(FileLock::try_acquire(&path, &me()).unwrap().is_some());
}

#[test]
fn pos_lock_identity_matches_the_path_until_the_file_is_renamed() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("host.lock");
    let moved = tmp.path().join("moved.lock");
    let lock = FileLock::try_acquire(&path, &me()).unwrap().unwrap();
    let id = lock.identity().unwrap();
    assert_eq!(file_identity(&path).unwrap(), id);

    fs::rename(&path, &moved).unwrap();
    assert_eq!(
        file_identity(&path),
        Err(FsError::Io(io::ErrorKind::NotFound))
    );
    // The handle still names the file it locked, which is now at the new path.
    assert_eq!(lock.identity().unwrap(), id);
    assert_eq!(file_identity(&moved).unwrap(), id);
    // A new file at the old path is another file.
    fs::write(&path, b"").unwrap();
    assert_ne!(file_identity(&path).unwrap(), id);
}

#[cfg(unix)]
#[test]
fn pos_lock_file_is_created_0600() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("host.lock");
    let _lock = FileLock::try_acquire(&path, &me()).unwrap().unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o7777,
        0o600
    );
}

#[cfg(unix)]
#[test]
fn pos_existing_own_lock_file_with_loose_mode_is_tightened() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("host.lock");
    fs::write(&path, b"").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
    let _lock = FileLock::try_acquire(&path, &me()).unwrap().unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o7777,
        0o600
    );
}

#[cfg(unix)]
#[test]
fn neg_lock_file_is_a_symlink() {
    let tmp = TempDir::new().unwrap();
    let real = tmp.path().join("real");
    fs::write(&real, b"").unwrap();
    let link = tmp.path().join("host.lock");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(matches!(
        FileLock::try_acquire(&link, &me()),
        Err(FsError::Link)
    ));
    // The file behind the link was not locked.
    assert!(FileLock::try_acquire(&real, &me()).unwrap().is_some());
    // A link that leads nowhere is refused too, and creates nothing.
    let dangling = tmp.path().join("dangling.lock");
    std::os::unix::fs::symlink(tmp.path().join("nowhere"), &dangling).unwrap();
    assert!(matches!(
        FileLock::try_acquire(&dangling, &me()),
        Err(FsError::Link)
    ));
    assert!(!tmp.path().join("nowhere").exists());
}

#[test]
fn neg_lock_file_is_a_directory() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("host.lock");
    fs::create_dir(&path).unwrap();
    assert!(matches!(
        FileLock::try_acquire(&path, &me()),
        Err(FsError::NotRegular)
    ));
}

#[test]
fn neg_lock_file_of_another_owner() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("host.lock");
    fs::write(&path, b"").unwrap();
    assert!(matches!(
        FileLock::try_acquire(&path, &not_me()),
        Err(FsError::ForeignOwner)
    ));
    // A refused file was not locked.
    assert!(FileLock::try_acquire(&path, &me()).unwrap().is_some());
}

#[cfg(unix)]
#[test]
fn neg_lock_file_with_two_links() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("host.lock");
    fs::write(&path, b"").unwrap();
    fs::hard_link(&path, tmp.path().join("other")).unwrap();
    assert!(matches!(
        FileLock::try_acquire(&path, &me()),
        Err(FsError::NotRegular)
    ));
}

#[test]
fn neg_lock_in_a_missing_folder() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("nope").join("host.lock");
    assert!(matches!(
        FileLock::try_acquire(&path, &me()),
        Err(FsError::Io(io::ErrorKind::NotFound))
    ));
}
