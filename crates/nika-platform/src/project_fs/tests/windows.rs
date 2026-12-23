//! A replaced project file keeps its access list. The lists are set and read back here through
//! Win32 calls of the tests' own, not through the code under test.
//!
//! Over 400 lines: the tests share the Win32 helpers above them.

use std::cell::Cell;
use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr;
use std::rc::Rc;

use ::windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE};
use ::windows::Win32::Security::Authorization::{SE_FILE_OBJECT, SetSecurityInfo};
use ::windows::Win32::Security::{
    ACE_FLAGS, ACL, ACL_REVISION, AddAccessAllowedAceEx, AddAccessDeniedAceEx,
    DACL_SECURITY_INFORMATION, GetKernelObjectSecurity, GetSecurityDescriptorControl,
    InitializeAcl, InitializeSecurityDescriptor, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, SE_DACL_AUTO_INHERITED, SE_DACL_PROTECTED, SECURITY_DESCRIPTOR,
    SetKernelObjectSecurity, SetSecurityDescriptorDacl, UNPROTECTED_DACL_SECURITY_INFORMATION,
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
/// The SID of the group `Guests`, which the user who runs the tests is not in.
const GUESTS: &str = "S-1-5-32-546";
/// The SID `OWNER RIGHTS`: an entry for it takes the place of what the owner has by being owner.
const OWNER_RIGHTS: &str = "S-1-3-4";
/// The access mask `FILE_GENERIC_READ`.
const READ: u32 = 0x0012_0089;
/// The right `SYNCHRONIZE`.
const SYNCHRONIZE: u32 = 0x0010_0000;

/// One entry to set: who, which rights, which inheritance flags.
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
            Some(acl.unwrap_or(ptr::null())),
            None,
        )
    }
    .ok()
    .unwrap();
}

/// An ACL of the `deny` entries and then the `allow` entries.
#[allow(
    unsafe_code,
    reason = "the ACL is built in a buffer the test owns with Win32 calls"
)]
fn acl_of(deny: &[Entry<'_>], allow: &[Entry<'_>]) -> Vec<u32> {
    // Words, because an ACL is aligned to 4 bytes; room for far more entries than a test sets.
    let mut buffer = vec![0_u32; 256];
    let acl = buffer.as_mut_ptr().cast::<ACL>();
    // SAFETY: `acl` points at 1024 writable bytes, aligned to 4.
    unsafe { InitializeAcl(acl, 1024, ACL_REVISION) }.unwrap();
    for &(sid, mask, flags) in deny {
        private_fs::with_sid(sid, |sid| {
            // SAFETY: the ACL was initialised above and has room, and `sid` is valid here.
            unsafe {
                AddAccessDeniedAceEx(acl, ACL_REVISION, ACE_FLAGS(u32::from(flags)), mask, sid)
            }
            .map_err(io::Error::from)
        })
        .unwrap();
    }
    for &(sid, mask, flags) in allow {
        private_fs::with_sid(sid, |sid| {
            // SAFETY: the ACL was initialised above and has room, and `sid` is valid here.
            unsafe {
                AddAccessAllowedAceEx(acl, ACL_REVISION, ACE_FLAGS(u32::from(flags)), mask, sid)
            }
            .map_err(io::Error::from)
        })
        .unwrap();
    }
    buffer
}

/// Sets `entries` on `path`; unprotected, the folder's inheritable entries come with them.
fn set_dacl(path: &Path, entries: &[Entry<'_>], protected: bool) {
    let acl = acl_of(&[], entries);
    set_list(path, Some(acl.as_ptr().cast::<ACL>()), protected);
}

/// Gives `path` exactly `entries`, unprotected, with the low-level call: nothing of the folder is
/// merged in, and the files below a folder do not hear of it.
#[allow(
    unsafe_code,
    reason = "a security descriptor is built over a buffer the test owns and set through a handle"
)]
fn set_list_exactly(path: &Path, entries: &[Entry<'_>]) {
    let acl = acl_of(&[], entries);
    let object = private_fs::open_handle(path, (READ_CONTROL | WRITE_DAC).0).unwrap();
    let mut descriptor = SECURITY_DESCRIPTOR::default();
    let pointer = PSECURITY_DESCRIPTOR((&raw mut descriptor).cast::<c_void>());
    // SAFETY: `pointer` points at a live, writable `SECURITY_DESCRIPTOR`; 1 is its one revision.
    unsafe { InitializeSecurityDescriptor(pointer, 1) }.unwrap();
    // SAFETY: the descriptor was initialised above, and `acl` outlives it.
    unsafe { SetSecurityDescriptorDacl(pointer, true, Some(acl.as_ptr().cast::<ACL>()), false) }
        .unwrap();
    // SAFETY: the handle is borrowed from `object`, which stays open for the call and was opened
    // with WRITE_DAC; the descriptor and its ACL are live.
    unsafe {
        SetKernelObjectSecurity(
            HANDLE(object.as_raw_handle()),
            DACL_SECURITY_INFORMATION,
            pointer,
        )
    }
    .unwrap();
}

/// The bits of the DACL's control word that say how it inherits, as they are stored:
/// `GetSecurityInfo` may hand back a converted descriptor.
#[allow(
    unsafe_code,
    reason = "the stored descriptor is read into a buffer the test owns"
)]
fn inheritance_bits(path: &Path) -> u16 {
    let object = private_fs::open_handle(path, READ_CONTROL.0).unwrap();
    let handle = HANDLE(object.as_raw_handle());
    let mut needed = 0_u32;
    // SAFETY: the handle is borrowed from `object`, which stays open for the call and was opened
    // with READ_CONTROL; no buffer is given, and `needed` is live.
    let sized = unsafe {
        GetKernelObjectSecurity(
            handle,
            DACL_SECURITY_INFORMATION.0,
            None,
            0,
            &raw mut needed,
        )
    };
    assert_eq!(
        sized.unwrap_err().code(),
        ERROR_INSUFFICIENT_BUFFER.to_hresult()
    );
    let length = needed;
    // 8-byte words, so that the descriptor is aligned.
    let words = usize::try_from(length).unwrap().div_ceil(size_of::<u64>());
    let mut buffer = vec![0_u64; words];
    let descriptor = PSECURITY_DESCRIPTOR(buffer.as_mut_ptr().cast::<c_void>());
    // SAFETY: the handle is as above, `buffer` holds at least `length` writable bytes, and
    // `needed` is live.
    unsafe {
        GetKernelObjectSecurity(
            handle,
            DACL_SECURITY_INFORMATION.0,
            Some(descriptor),
            length,
            &raw mut needed,
        )
    }
    .unwrap();
    let (mut control, mut revision) = (0_u16, 0_u32);
    // SAFETY: the descriptor is in `buffer`, which is live, and both out pointers are live.
    unsafe { GetSecurityDescriptorControl(descriptor, &raw mut control, &raw mut revision) }
        .unwrap();
    control & (SE_DACL_PROTECTED.0 | SE_DACL_AUTO_INHERITED.0)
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
    // A deny entry too: one that is lost opens the file.
    let acl = acl_of(&[(GUESTS, READ, 0)], &[(&user(), FULL_CONTROL, 0)]);
    set_list(&target, Some(acl.as_ptr().cast::<ACL>()), true);
    let before = dacl_of(&target).unwrap();
    let bits = inheritance_bits(&target);
    assert!(before.protected);
    assert_ne!(bits & SE_DACL_PROTECTED.0, 0);
    assert!(
        before
            .aces
            .iter()
            .all(|ace| !ace.allow || ace.sid == user()),
        "{before:?}"
    );
    assert!(
        before
            .aces
            .iter()
            .any(|ace| !ace.allow && ace.sid == GUESTS),
        "{before:?}"
    );

    root.write("shared/a.txt", b"new", NewFile::Shared).unwrap();

    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(dacl_of(&target).unwrap(), before);
    assert_eq!(inheritance_bits(&target), bits);
    assert_eq!(listing(&folder), ["a.txt", "control.txt"]);
}

/// "Not protected" does not mean that the folder's entries were ever merged in.
#[test]
fn neg_windows_an_unprotected_list_without_the_folders_entries_gets_none() {
    let (_tmp, folder, root) = shared_project();
    control(&folder);
    let target = folder.join("a.txt");
    fs::write(&target, b"old").unwrap();
    set_list_exactly(&target, &[(&user(), FULL_CONTROL, 0)]);
    let before = dacl_of(&target).unwrap();
    let bits = inheritance_bits(&target);
    // Neither protected nor marked as inherited, as it is stored; `before` may say otherwise.
    assert_eq!(bits, 0);
    assert!(before.aces.iter().all(|ace| ace.sid != USERS), "{before:?}");

    root.write("shared/a.txt", b"new", NewFile::Shared).unwrap();

    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(dacl_of(&target).unwrap(), before);
    assert_eq!(inheritance_bits(&target), bits);
}

#[test]
fn neg_windows_an_entry_the_folder_gained_without_the_file_is_not_added() {
    let (_tmp, folder, root) = shared_project();
    let target = folder.join("a.txt");
    fs::write(&target, b"old").unwrap();
    let before = dacl_of(&target).unwrap();
    let flags = OBJECT_INHERIT | CONTAINER_INHERIT;
    set_list_exactly(
        &folder,
        &[(&user(), FULL_CONTROL, flags), (EVERYONE, READ, flags)],
    );
    let gives = |path: &Path| {
        let dacl = dacl_of(path).unwrap();
        dacl.aces.iter().any(|ace| ace.sid == EVERYONE)
    };
    // A file made now shows that the folder gives the entry, and the old one did not hear of it.
    let made = folder.join("made.txt");
    fs::write(&made, b"made").unwrap();
    assert!(gives(&made));
    assert_eq!(dacl_of(&target).unwrap(), before);
    let bits = inheritance_bits(&target);

    root.write("shared/a.txt", b"new", NewFile::Shared).unwrap();

    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(dacl_of(&target).unwrap(), before);
    assert_eq!(inheritance_bits(&target), bits);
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
    let bits = inheritance_bits(&target);
    assert_ne!(bits & SE_DACL_AUTO_INHERITED.0, 0);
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
    assert_eq!(inheritance_bits(&target), bits);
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
    set_list(&target, None, true);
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
