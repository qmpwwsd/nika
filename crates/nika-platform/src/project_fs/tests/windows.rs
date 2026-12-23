//! A replaced project file keeps its access list. The lists are set and read back here through
//! Win32 calls of the tests' own, not through the code under test.

use std::cell::Cell;
use std::fs;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr;
use std::rc::Rc;

use ::windows::Win32::Foundation::HANDLE;
use ::windows::Win32::Security::Authorization::{SE_FILE_OBJECT, SetSecurityInfo};
use ::windows::Win32::Security::{
    ACE_FLAGS, ACL, ACL_REVISION, AddAccessAllowedAceEx, DACL_SECURITY_INFORMATION, InitializeAcl,
    PROTECTED_DACL_SECURITY_INFORMATION, UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use ::windows::Win32::Storage::FileSystem::{READ_CONTROL, WRITE_DAC};

use super::{listing, project};
use crate::private_fs::tests::dacl::{
    CONTAINER_INHERIT, FULL_CONTROL, INHERITED, OBJECT_INHERIT, dacl_of,
};
use crate::private_fs::tests::me;
use crate::private_fs::{self, FsError};
use crate::project_fs::{NewFile, ProjectRoot, sys};
use crate::testing::TempDir;
use crate::testing::windows::make_junction;
use crate::user::Owner;

/// The SID `Everyone`.
const EVERYONE: &str = "S-1-1-0";
/// The SID of the group `Users`.
const USERS: &str = "S-1-5-32-545";
/// The SID `OWNER RIGHTS`: an entry for it takes the place of what the owner has by being owner.
const OWNER_RIGHTS: &str = "S-1-3-4";
/// The access mask `FILE_GENERIC_READ`.
const READ: u32 = 0x0012_0089;
/// The right `SYNCHRONIZE`.
const SYNCHRONIZE: u32 = 0x0010_0000;

/// One allow entry to set: who, which rights, which inheritance flags.
type Entry<'a> = (&'a str, u32, u8);

fn user() -> String {
    match me() {
        Owner::Sid(sid) => sid,
        Owner::Uid(uid) => panic!("a uid on Windows: {uid}"),
    }
}

/// Gives `path` the list `acl` (`None` is a null list, open to everyone).
#[allow(unsafe_code, reason = "the list is set through the object's handle")]
fn set_list(path: &Path, acl: Option<*const ACL>, protected: bool) {
    let object = private_fs::open_handle(path, (READ_CONTROL | WRITE_DAC).0).unwrap();
    let inheritance = if protected {
        PROTECTED_DACL_SECURITY_INFORMATION
    } else {
        UNPROTECTED_DACL_SECURITY_INFORMATION
    };
    // SAFETY: the handle is borrowed from `object`, which stays open for the call and was opened
    // with WRITE_DAC; the caller keeps the ACL, when there is one, alive for the call.
    unsafe {
        SetSecurityInfo(
            HANDLE(object.as_raw_handle()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | inheritance,
            None,
            None,
            acl,
            None,
        )
    }
    .ok()
    .unwrap();
}

/// Sets `entries` on `path`; unprotected, the folder's inheritable entries come with them.
#[allow(
    unsafe_code,
    reason = "the ACL is built in a buffer the test owns with Win32 calls"
)]
fn set_dacl(path: &Path, entries: &[Entry<'_>], protected: bool) {
    // Words, because an ACL is aligned to 4 bytes; room for far more entries than a test sets.
    let mut buffer = vec![0_u32; 256];
    let acl = buffer.as_mut_ptr().cast::<ACL>();
    // SAFETY: `acl` points at 1024 writable bytes, aligned to 4.
    unsafe { InitializeAcl(acl, 1024, ACL_REVISION) }.unwrap();
    for &(sid, mask, flags) in entries {
        private_fs::with_sid(sid, |sid| {
            // SAFETY: the ACL was initialised above and has room, and `sid` is valid here.
            unsafe {
                AddAccessAllowedAceEx(acl, ACL_REVISION, ACE_FLAGS(u32::from(flags)), mask, sid)
            }
            .map_err(io::Error::from)
        })
        .unwrap();
    }
    set_list(path, Some(acl.cast_const()), protected);
}

/// A project with a folder `shared` whose files inherit full access for the user and read access
/// for `Users`.
fn shared_project() -> (TempDir, PathBuf, ProjectRoot) {
    let (tmp, real, root) = project();
    let folder = real.join("shared");
    fs::create_dir(&folder).unwrap();
    let flags = OBJECT_INHERIT | CONTAINER_INHERIT;
    let entries = [(&*user(), FULL_CONTROL, flags), (USERS, READ, flags)];
    set_dacl(&folder, &entries, true);
    (tmp, folder, root)
}

/// A file made by the OS alone in `folder`, which shows what a new file there is given.
fn control(folder: &Path) -> PathBuf {
    let path = folder.join("control.txt");
    fs::write(&path, b"control").unwrap();
    let dacl = dacl_of(&path).unwrap();
    assert!(dacl.aces.iter().any(|ace| ace.sid == USERS), "{dacl:?}");
    path
}

#[test]
fn pos_windows_a_replaced_file_keeps_a_dacl_closed_to_others() {
    let (_tmp, folder, root) = shared_project();
    control(&folder);
    let target = folder.join("a.txt");
    fs::write(&target, b"old").unwrap();
    set_dacl(&target, &[(&user(), FULL_CONTROL, 0)], true);
    let before = dacl_of(&target).unwrap();
    assert!(before.protected);
    assert!(
        before.aces.iter().all(|ace| ace.sid == user()),
        "{before:?}"
    );

    root.write("shared/a.txt", b"new", NewFile::Shared).unwrap();

    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(dacl_of(&target).unwrap(), before);
    assert_eq!(listing(&folder), ["a.txt", "control.txt"]);
}

#[test]
fn pos_windows_a_replaced_file_that_inherits_still_inherits() {
    let (_tmp, folder, root) = shared_project();
    let target = folder.join("a.txt");
    fs::write(&target, b"old").unwrap();
    // An entry of the file's own, so that the folder's list alone is not the answer.
    set_dacl(&target, &[(EVERYONE, READ, 0)], false);
    let before = dacl_of(&target).unwrap();
    assert!(!before.protected);
    let has = |sid: &str, inherited: u8| {
        before
            .aces
            .iter()
            .any(|ace| ace.sid == sid && ace.flags & INHERITED == inherited)
    };
    assert!(has(EVERYONE, 0) && has(USERS, INHERITED), "{before:?}");

    root.write("shared/a.txt", b"new", NewFile::Shared).unwrap();

    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(dacl_of(&target).unwrap(), before);
}

#[test]
fn pos_windows_a_new_file_takes_its_folders_acl() {
    let (_tmp, folder, root) = shared_project();
    let control = control(&folder);

    root.write("shared/new.txt", b"new", NewFile::Private)
        .unwrap();

    let made = dacl_of(&folder.join("new.txt")).unwrap();
    assert!(!made.protected);
    assert_eq!(made, dacl_of(&control).unwrap());
}

#[test]
fn neg_windows_a_write_whose_dacl_cannot_be_set_leaves_the_old_file() {
    let (_tmp, folder, root) = shared_project();
    let target = folder.join("a.txt");
    fs::write(&target, b"old").unwrap();
    set_dacl(&target, &[(&user(), FULL_CONTROL, 0)], true);
    let before = dacl_of(&target).unwrap();

    let written = root.write_with(
        "shared/a.txt",
        b"new",
        NewFile::Shared,
        &|| {},
        &|| {},
        &|_, _, _| Err(io::Error::from(io::ErrorKind::PermissionDenied)),
    );

    assert_eq!(written, Err(FsError::Io(io::ErrorKind::PermissionDenied)));
    assert_eq!(fs::read(&target).unwrap(), b"old");
    assert_eq!(dacl_of(&target).unwrap(), before);
    assert_eq!(listing(&folder), ["a.txt"]);
}

#[test]
fn neg_windows_a_file_reached_through_a_junction_is_not_at_that_path() {
    let (_tmp, real, _root) = project();
    let folder = real.join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("a.txt"), b"x").unwrap();
    let junction = real.join("junction");
    make_junction(&junction, &folder).unwrap();

    let (file, _) = sys::open_file(&junction.join("a.txt"), &me()).unwrap();

    assert!(!sys::is_at(&file, &junction.join("a.txt")));
    assert!(sys::is_at(&file, &folder.join("a.txt")));
}

/// Until it is closed, with its final list set, the temp file is not to be read by anyone else.
#[test]
fn neg_windows_the_temp_file_cannot_be_opened_while_it_is_made() {
    let (_tmp, folder, root) = shared_project();
    // The step borrows nothing: it is given its own copies.
    let refused = Rc::new(Cell::new(None));
    let (seen, inside) = (Rc::clone(&refused), folder.clone());
    let try_to_read = move |file: &fs::File, access: Option<&sys::Access>, mode: u32| {
        let temps: Vec<String> = listing(&inside)
            .into_iter()
            .filter(|name| Path::new(name).extension() == Some("tmp".as_ref()))
            .collect();
        assert_eq!(temps.len(), 1, "{temps:?}");
        let opened = fs::File::open(inside.join(&temps[0]));
        seen.set(opened.err().and_then(|e| e.raw_os_error()));
        sys::set_access(file, access, mode)
    };

    let written = root.write_with(
        "shared/a.txt",
        b"new",
        NewFile::Shared,
        &|| {},
        &|| {},
        &try_to_read,
    );

    // ERROR_SHARING_VIOLATION.
    assert_eq!(refused.get(), Some(32));
    written.unwrap();
    assert_eq!(fs::read(folder.join("a.txt")).unwrap(), b"new");
}

/// A null list is open to everyone. It is not carried over: the new file takes the folder's list,
/// as 0.x made a new file of the folder's and never gave write access to others.
#[test]
fn pos_windows_a_file_with_no_dacl_is_replaced_by_one_with_its_folders_acl() {
    let (_tmp, folder, root) = shared_project();
    let control = control(&folder);
    let target = folder.join("a.txt");
    fs::write(&target, b"old").unwrap();
    set_list(&target, Some(ptr::null()), true);
    // The reader refuses a missing list, which shows that the file has none.
    assert!(dacl_of(&target).is_err());

    root.write("shared/a.txt", b"new", NewFile::Shared).unwrap();

    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(dacl_of(&target).unwrap(), dacl_of(&control).unwrap());
}

#[test]
fn neg_windows_a_dacl_that_cannot_be_read_is_an_error_and_not_a_null_dacl() {
    let (_tmp, folder, _root) = shared_project();
    let target = folder.join("a.txt");
    fs::write(&target, b"old").unwrap();
    // Every right but the one to read the list, and nothing for the owner as owner.
    let entries = [
        (&*user(), FULL_CONTROL & !READ_CONTROL.0, 0),
        (OWNER_RIGHTS, SYNCHRONIZE, 0),
    ];
    set_dacl(&target, &entries, true);

    assert!(matches!(
        sys::existing_access(&target),
        Err(FsError::Io(io::ErrorKind::PermissionDenied))
    ));
}
