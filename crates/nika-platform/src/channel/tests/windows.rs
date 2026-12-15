//! Windows-only channel tests: the S19 pipe-name rules, the pipe's DACL, what a server may do
//! with a client, and the flags every instance is made with. They run in CI on Windows; none of
//! them has run on the machine this file was written on.
//!
//! Test pipes are named `\\.\pipe\nika-test-<16 hex>`, never the real name of the user.

use std::ffi::c_void;
use std::fs;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr;

use ::windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use ::windows::Win32::Security::Authorization::{
    GetSecurityInfo, SE_FILE_OBJECT, SE_KERNEL_OBJECT, SE_OBJECT_TYPE,
};
use ::windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce,
    GetSecurityDescriptorControl, GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, RevertToSelf,
    SE_DACL_PROTECTED, SECURITY_IMPERSONATION_LEVEL, SecurityIdentification, TOKEN_QUERY,
    TokenImpersonationLevel,
};
use ::windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED};
use ::windows::Win32::System::Pipes::{
    GetNamedPipeInfo, ImpersonateNamedPipeClient, NAMED_PIPE_MODE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_SERVER_END, PIPE_TYPE_MESSAGE,
};
use ::windows::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};

use super::{ChannelError, Conn, Endpoint, Listener, me};
use crate::channel::windows as sys;
use crate::channel::{bind_pipe_with_fallback, resolve_pipe_name};
use crate::private_fs::ensure_private_dir;
use crate::private_fs::tests::link_to_file;
use crate::rand::random_bytes;
use crate::testing::TempDir;
use crate::user::Owner;

/// A pipe name no other test and no real nika uses.
pub(super) fn test_pipe_name() -> String {
    format!(
        r"\\.\pipe\nika-test-{:016x}",
        u64::from_be_bytes(random_bytes::<8>().unwrap())
    )
}

/// A private `run` folder in a folder of the test's own.
fn private_run() -> (TempDir, PathBuf) {
    let tmp = TempDir::new().unwrap();
    let run = tmp.path().join("run");
    ensure_private_dir(&run, &me()).unwrap();
    (tmp, run)
}

/// The handle of the pipe end a connection holds.
fn handle_of(conn: &Conn) -> HANDLE {
    HANDLE(conn.0.handle.as_raw_handle())
}

/// A name is the base, a dash and 16 lowercase hex digits.
fn is_suffixed(base: &str, name: &str) -> bool {
    name.strip_prefix(base)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|hex| {
            hex.len() == 16 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

#[test]
fn pos_s19_squatted_pipe_name_gets_suffix_and_clients_find_it() {
    let (_tmp, run) = private_run();
    let base = test_pipe_name();
    // Someone holds the base name first.
    let squatter = Listener::bind(&Endpoint::Pipe(base.clone())).unwrap();
    let (listener, name) = bind_pipe_with_fallback(&base, &run, &me()).unwrap();
    assert!(is_suffixed(&base, &name), "{name}");
    // The name file holds exactly the name, and only the user can use it.
    let file = run.join("pipe.name");
    assert_eq!(fs::read(&file).unwrap(), name.as_bytes());
    let Owner::Sid(sid) = me() else {
        unreachable!("a Windows owner is a SID")
    };
    let file_handle = fs::OpenOptions::new().read(true).open(&file).unwrap();
    let dacl = dacl_of(HANDLE(file_handle.as_raw_handle()), SE_FILE_OBJECT).unwrap();
    assert_eq!(dacl.entries, [Entry { allow: true, sid }]);
    // A client resolves the name and reaches the listener that bound it, not the squatter.
    assert_eq!(resolve_pipe_name(&base, &run, &me()), name);
    let mut client = Conn::connect(&Endpoint::Pipe(resolve_pipe_name(&base, &run, &me()))).unwrap();
    let mut accepted = listener.accept().unwrap();
    client.write_all(b"hi").unwrap();
    let mut got = [0_u8; 2];
    accepted.conn.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"hi");
    drop(squatter);
}

#[test]
fn neg_pipe_name_file_is_ignored_unless_it_extends_the_base() {
    let (_tmp, run) = private_run();
    let base = test_pipe_name();
    let file = run.join("pipe.name");
    let good = format!("{base}-0123456789abcdef");
    // The exact name is taken.
    fs::write(&file, good.as_bytes()).unwrap();
    assert_eq!(resolve_pipe_name(&base, &run, &me()), good);
    // Another pipe, a suffix that is not hex, a name with a newline, 200 bytes: the base.
    let refused: [Vec<u8>; 4] = [
        br"\\.\pipe\other".to_vec(),
        format!("{base}-xyz").into_bytes(),
        format!("{good}\n").into_bytes(),
        vec![b'a'; 200],
    ];
    for bytes in refused {
        fs::write(&file, &bytes).unwrap();
        assert_eq!(resolve_pipe_name(&base, &run, &me()), base);
    }
    // A file that is too long to be a name, and no file at all.
    fs::write(&file, vec![b'a'; 4096]).unwrap();
    assert_eq!(resolve_pipe_name(&base, &run, &me()), base);
    fs::remove_file(&file).unwrap();
    assert_eq!(resolve_pipe_name(&base, &run, &me()), base);
    // A link that leads to a file with a good name: not followed.
    let target = run.join("target.txt");
    fs::write(&target, good.as_bytes()).unwrap();
    link_to_file(&target, &file);
    assert_eq!(resolve_pipe_name(&base, &run, &me()), base);
}

#[test]
fn pos_free_base_name_removes_an_old_pipe_name_file() {
    let (_tmp, run) = private_run();
    let base = test_pipe_name();
    let file = run.join("pipe.name");
    fs::write(&file, format!("{base}-0123456789abcdef")).unwrap();
    let (_listener, name) = bind_pipe_with_fallback(&base, &run, &me()).unwrap();
    assert_eq!(name, base);
    assert!(!file.exists());
    assert_eq!(resolve_pipe_name(&base, &run, &me()), base);
}

#[test]
fn neg_a_name_file_that_cannot_be_removed_fails_the_bind() {
    let (_tmp, run) = private_run();
    let base = test_pipe_name();
    // A folder named `pipe.name` cannot be removed as a file: the bind fails and does not leave
    // clients to resolve to an old name.
    fs::create_dir(run.join("pipe.name")).unwrap();
    let e = bind_pipe_with_fallback(&base, &run, &me()).unwrap_err();
    assert!(matches!(e, ChannelError::Io(_)), "{e:?}");
}

#[test]
fn neg_a_taken_pipe_name_cannot_be_bound_again() {
    let endpoint = Endpoint::Pipe(test_pipe_name());
    let _first = Listener::bind(&endpoint).unwrap();
    // `FILE_FLAG_FIRST_PIPE_INSTANCE` on a name that has an instance is `ERROR_ACCESS_DENIED`
    // (documented, not observed here); which kind that maps to is not pinned.
    let error = Listener::bind(&endpoint).unwrap_err();
    assert!(matches!(error, ChannelError::Io(_)), "{error:?}");
}

#[test]
fn neg_a_name_that_is_not_a_pipe_name_is_refused() {
    for name in [
        r"C:\Users\someone\file".to_owned(),
        r"\\.\pipe\".to_owned(),
        "nika".to_owned(),
        format!("{}\0", test_pipe_name()),
    ] {
        let endpoint = Endpoint::Pipe(name);
        assert_eq!(
            Listener::bind(&endpoint).unwrap_err(),
            ChannelError::Io(io::ErrorKind::InvalidInput)
        );
        assert_eq!(
            Conn::connect(&endpoint).unwrap_err(),
            ChannelError::Io(io::ErrorKind::InvalidInput)
        );
    }
}

#[test]
fn pos_a_second_client_connects_while_the_first_is_served() {
    let endpoint = Endpoint::Pipe(test_pipe_name());
    let listener = Listener::bind(&endpoint).unwrap();
    let mut first = Conn::connect(&endpoint).unwrap();
    let mut first_served = listener.accept().unwrap().conn;
    // The next instance was made before the first accept returned: no accept runs now, and the
    // second client still gets in.
    let mut second = Conn::connect(&endpoint).unwrap();
    let mut second_served = listener.accept().unwrap().conn;
    first.write_all(b"1").unwrap();
    second.write_all(b"2").unwrap();
    let mut got = [0_u8; 1];
    first_served.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"1");
    second_served.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"2");
}

#[test]
fn neg_pipe_rejects_remote_clients_flag_is_set() {
    // Windows does not report the flag back, so the flags the code passes are asserted: for the
    // first instance and for the later ones.
    for first in [true, false] {
        let (open_mode, pipe_mode) = sys::pipe_flags(first);
        assert!(
            pipe_mode.contains(PIPE_REJECT_REMOTE_CLIENTS),
            "first {first}"
        );
        assert!(!pipe_mode.contains(PIPE_TYPE_MESSAGE), "first {first}");
        assert!(open_mode.contains(FILE_FLAG_OVERLAPPED), "first {first}");
        assert_eq!(open_mode.contains(FILE_FLAG_FIRST_PIPE_INSTANCE), first);
    }
    // What Windows does report: the server end of a byte pipe, and the client end of one.
    let endpoint = Endpoint::Pipe(test_pipe_name());
    let listener = Listener::bind(&endpoint).unwrap();
    let client = Conn::connect(&endpoint).unwrap();
    let accepted = listener.accept().unwrap();
    let server_flags = pipe_info_flags(handle_of(&accepted.conn));
    let client_flags = pipe_info_flags(handle_of(&client));
    assert!(server_flags.contains(PIPE_SERVER_END));
    assert!(!client_flags.contains(PIPE_SERVER_END));
    assert!(!server_flags.contains(PIPE_TYPE_MESSAGE));
    assert!(!client_flags.contains(PIPE_TYPE_MESSAGE));
}

#[allow(
    unsafe_code,
    reason = "GetNamedPipeInfo fills a flags value this test owns"
)]
fn pipe_info_flags(pipe: HANDLE) -> NAMED_PIPE_MODE {
    let mut flags = NAMED_PIPE_MODE(0);
    // SAFETY: `pipe` is a pipe handle the caller keeps open, and `flags` is a live out pointer.
    unsafe { GetNamedPipeInfo(pipe, Some(&raw mut flags), None, None, None) }.unwrap();
    flags
}

#[test]
fn pos_pipe_dacl_is_user_only() {
    let endpoint = Endpoint::Pipe(test_pipe_name());
    let listener = Listener::bind(&endpoint).unwrap();
    let _client = Conn::connect(&endpoint).unwrap();
    let accepted = listener.accept().unwrap();
    let dacl = dacl_of(handle_of(&accepted.conn), SE_KERNEL_OBJECT).unwrap();
    let Owner::Sid(sid) = me() else {
        unreachable!("a Windows owner is a SID")
    };
    // One entry that allows the user, and nothing inherited from anywhere: the masks and the
    // inheritance flags of the entry are the ACL builder's own business.
    assert!(dacl.protected);
    assert_eq!(dacl.entries, [Entry { allow: true, sid }]);
}

#[test]
fn neg_client_allows_identification_only() {
    let endpoint = Endpoint::Pipe(test_pipe_name());
    let listener = Listener::bind(&endpoint).unwrap();
    let mut client = Conn::connect(&endpoint).unwrap();
    let mut accepted = listener.accept().unwrap();
    // A server may impersonate only once it has read from the client.
    client.write_all(b"x").unwrap();
    let mut got = [0_u8; 1];
    accepted.conn.read_exact(&mut got).unwrap();
    let level = impersonation_level(handle_of(&accepted.conn));
    // `RevertToSelf` has run before this assert.
    assert_eq!(level.unwrap(), SecurityIdentification);
}

/// The impersonation level the server gets for the client of `server`, read from the thread token
/// while impersonating. The thread reverts before this returns, whatever happened.
#[allow(
    unsafe_code,
    reason = "impersonation and the thread token have no Rust counterpart"
)]
fn impersonation_level(server: HANDLE) -> io::Result<SECURITY_IMPERSONATION_LEVEL> {
    // SAFETY: `server` is a server pipe handle the caller keeps open.
    unsafe { ImpersonateNamedPipeClient(server) }?;
    let level = thread_token_level();
    // SAFETY: no argument. A failed revert is reported after the level, which is read already.
    let reverted = unsafe { RevertToSelf() };
    let level = level?;
    reverted?;
    Ok(level)
}

/// The impersonation level of the token this thread impersonates with.
#[allow(
    unsafe_code,
    reason = "the thread token is opened, read and closed through Win32 calls"
)]
fn thread_token_level() -> io::Result<SECURITY_IMPERSONATION_LEVEL> {
    let mut token = HANDLE::default();
    // SAFETY: the thread handle is a pseudo handle; `token` is a live out pointer. The token is
    // opened as the process (`true`): an identification-level token cannot open itself.
    unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &raw mut token) }?;
    // SAFETY: the token was opened above, is valid and is closed only by this owner.
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let mut level = SECURITY_IMPERSONATION_LEVEL(0);
    let mut returned = 0_u32;
    // SAFETY: `level` is 4 writable bytes, the size of the level, and both pointers are live.
    unsafe {
        GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenImpersonationLevel,
            Some((&raw mut level).cast::<c_void>()),
            4,
            &raw mut returned,
        )
    }?;
    Ok(level)
}

/// One entry of a DACL.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    /// An allow entry (a deny entry is `false`).
    allow: bool,
    /// Who it is for, as `S-1-…`.
    sid: String,
}

/// A DACL, read back.
#[derive(Debug)]
struct Dacl {
    /// The DACL takes nothing from a parent (`SE_DACL_PROTECTED`).
    protected: bool,
    entries: Vec<Entry>,
}

/// The DACL of the object `handle` names, read back from the OS. The handle needs `READ_CONTROL`.
#[allow(
    unsafe_code,
    reason = "the DACL is read through a Win32 call and the descriptor it allocates is freed here"
)]
fn dacl_of(handle: HANDLE, kind: SE_OBJECT_TYPE) -> io::Result<Dacl> {
    let mut acl: *mut ACL = ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `handle` is open for the call, and both out pointers are live.
    unsafe {
        GetSecurityInfo(
            handle,
            kind,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&raw mut acl),
            None,
            Some(&raw mut descriptor),
        )
    }
    .ok()?;
    let dacl = read_dacl(acl, descriptor);
    // SAFETY: the descriptor was allocated by the call above, the ACL points into it and has been
    // copied out, and the descriptor is freed only here.
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    dacl
}

/// The ACE type of an access-allowed entry, and of an access-denied entry (same layout).
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
const ACCESS_DENIED_ACE_TYPE: u8 = 1;

#[allow(
    unsafe_code,
    reason = "the ACL belongs to the descriptor GetSecurityInfo allocated and is read through raw pointers"
)]
fn read_dacl(acl: *mut ACL, descriptor: PSECURITY_DESCRIPTOR) -> io::Result<Dacl> {
    if acl.is_null() {
        return Err(io::Error::other(
            "the object has no DACL, which gives everybody access",
        ));
    }
    let mut control = 0_u16;
    let mut revision = 0_u32;
    // SAFETY: `descriptor` came from GetSecurityInfo and is not freed yet; both out pointers are
    // live.
    unsafe { GetSecurityDescriptorControl(descriptor, &raw mut control, &raw mut revision) }?;
    // SAFETY: `acl` is not null and points into `descriptor`, which is not freed yet.
    let count = u32::from(unsafe { (*acl).AceCount });
    let mut entries = Vec::new();
    for index in 0..count {
        let mut ace: *mut c_void = ptr::null_mut();
        // SAFETY: `index` is below the entry count of this ACL, and `ace` is a live out pointer.
        unsafe { GetAce(acl, index, &raw mut ace) }?;
        entries.push(read_entry(ace.cast_const())?);
    }
    Ok(Dacl {
        protected: control & SE_DACL_PROTECTED.0 != 0,
        entries,
    })
}

#[allow(
    unsafe_code,
    reason = "an ACE is read through the pointer GetAce returned"
)]
fn read_entry(ace: *const c_void) -> io::Result<Entry> {
    // SAFETY: GetAce returned `ace`, which points at an entry inside the descriptor; every entry
    // starts with a header.
    let header = unsafe { *ace.cast::<ACE_HEADER>() };
    let allow = match header.AceType {
        ACCESS_ALLOWED_ACE_TYPE => true,
        ACCESS_DENIED_ACE_TYPE => false,
        other => {
            return Err(io::Error::other(format!(
                "an ACE of type {other}, which the tests do not read"
            )));
        }
    };
    let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
    // SAFETY: an allowed and a denied entry share one layout, the header, the mask and then the
    // SID, which starts at `SidStart`; the entry is inside the descriptor, which is not freed yet.
    let sid = unsafe { PSID((&raw const (*ace).SidStart).cast_mut().cast::<c_void>()) };
    Ok(Entry {
        allow,
        sid: crate::user::win::sid_to_string(sid)?,
    })
}
