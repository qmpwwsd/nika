//! Windows: a DACL on the host's own process and threads, so that another program of the same user
//! cannot open them to operate on, read or write their memory, copy their handles, start a thread
//! in them, create a process from them, suspend them, set their context, or rewrite the DACL.
//!
//! One function builds the entries of the DACL ([`Descriptor`]) and two paths use it:
//!
//! - the start of the host (`process::windows`) hands the descriptor to `CreateProcessW`, so the
//!   process and its first thread have it from the first instruction and no handle opened in
//!   between keeps a right (S3, Task 13);
//! - [`deny_user`], which the host calls on itself, sets the same DACL on the process and on every
//!   thread that exists then. It is the same descriptor, so a host started the first way has the
//!   same DACL already. An object that has it is not written again: the DACL takes `WRITE_DAC` from
//!   the user, so the write may be refused, and what the DACL says is read back and compared
//!   instead (`holds`).
//!
//! This is a speed bump, not a boundary. The user owns the process, and the owner of an object has
//! an implicit `READ_CONTROL | WRITE_DAC` unless an OWNER RIGHTS entry is in its DACL. The DACL
//! therefore has one: it grants the owner only the two rights a client needs (query and wait), and
//! the user's own entry is cut by an explicit deny of `WRITE_DAC` and `WRITE_OWNER`. What remains:
//! a debug privilege in the caller's token opens any process, and a thread made after
//! [`deny_user`] takes the token's default DACL (see `restrict_new_threads`, which is built and
//! measured by the tests and not used). The other ways round are listed for ADR 0023.
//!
//! This module compiles on every CI run but its tests run only on Windows.

use std::io;
use std::mem::size_of;
use std::ptr;
use std::slice;

use ::windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_SUCCESS, HANDLE,
    HLOCAL, LocalFree, WIN32_ERROR,
};
use ::windows::Win32::Security::Authorization::{
    ACCESS_MODE, DENY_ACCESS, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetSecurityInfo,
    NO_MULTIPLE_TRUSTEE, SE_KERNEL_OBJECT, SetEntriesInAclW, SetSecurityInfo, TRUSTEE_IS_SID,
    TRUSTEE_IS_USER, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_TYPE, TRUSTEE_W,
};
use ::windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, InitializeSecurityDescriptor, NO_INHERITANCE,
    PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
    SetSecurityDescriptorDacl,
};
use ::windows::Win32::Storage::FileSystem::{READ_CONTROL, SYNCHRONIZE, WRITE_DAC, WRITE_OWNER};
use ::windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use ::windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetCurrentThreadId, OpenProcess, OpenThread,
    PROCESS_ACCESS_RIGHTS, PROCESS_ALL_ACCESS, PROCESS_CREATE_PROCESS, PROCESS_CREATE_THREAD,
    PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SUSPEND_RESUME,
    PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE, THREAD_ACCESS_RIGHTS,
    THREAD_ALL_ACCESS, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
};
use ::windows::core::{Owned, PWSTR};

use super::dacl::{self, Ace};
use crate::private_fs::with_sid;
use crate::user::win;

/// The revision a security descriptor is initialised with (`SECURITY_DESCRIPTOR_REVISION`).
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

/// The SID of the local system, which keeps every right: the OS itself and the anti-virus run as it.
const SYSTEM_SID: &str = "S-1-5-18";

/// The SID `OWNER RIGHTS`. An entry for it replaces the implicit `READ_CONTROL | WRITE_DAC` the
/// owner of an object has with the rights the entry gives.
const OWNER_RIGHTS_SID: &str = "S-1-3-4";

/// What the entries of one DACL say. The user is denied `deny` and granted `all` without `deny`
/// (the two never overlap: `SetEntriesInAclW` takes the denied bits out of a trustee's allow entry
/// and the allowed bits out of its deny entry when they overlap, so an overlap could lose the
/// deny), the owner is given `kept` and nothing else (when `owner_rights` is set), and the system
/// is given `all`.
#[derive(Clone, Copy)]
struct Shape {
    /// The rights the user is denied.
    deny: u32,
    /// The rights the OWNER RIGHTS entry grants.
    kept: u32,
    /// The rights the user and the system are granted, the user without `deny`.
    all: u32,
    /// Whether the OWNER RIGHTS entry is there.
    owner_rights: bool,
}

/// What the descriptor is for. The same bit means another right on a process and on a thread
/// (`0x0002` is `PROCESS_CREATE_THREAD` and `THREAD_SUSPEND_RESUME`), so each has its own masks.
#[derive(Clone, Copy)]
pub(crate) enum Target {
    /// The process: its memory, its handles, its threads and its DACL.
    Process,
    /// A thread: its context, its suspend count and its DACL.
    Thread,
}

/// The rights of the host's process that the user is denied. Everything else the DACL grants stays,
/// the query and wait rights among it, which a client needs to check the host (S10).
const PROCESS_DENIED: u32 = PROCESS_VM_OPERATION.0
    | PROCESS_VM_READ.0
    | PROCESS_VM_WRITE.0
    | PROCESS_DUP_HANDLE.0
    | PROCESS_CREATE_THREAD.0
    | PROCESS_CREATE_PROCESS.0
    | PROCESS_SUSPEND_RESUME.0
    | WRITE_DAC.0
    | WRITE_OWNER.0;

/// The rights of a thread of the host that the user is denied. `THREAD_GET_CONTEXT` is not among
/// them (it reads registers, which `PROCESS_VM_READ` denial does not cover; named in the report
/// of Task 13 as an open note).
const THREAD_DENIED: u32 =
    THREAD_SET_CONTEXT.0 | THREAD_SUSPEND_RESUME.0 | WRITE_DAC.0 | WRITE_OWNER.0;

/// The two rights `nika status` and the client need on the host: ask what it is, wait for it.
const PROCESS_KEPT: u32 = PROCESS_QUERY_LIMITED_INFORMATION.0 | SYNCHRONIZE.0;

/// The same two for a thread.
const THREAD_KEPT: u32 = THREAD_QUERY_LIMITED_INFORMATION.0 | SYNCHRONIZE.0;

impl Target {
    const fn shape(self) -> Shape {
        match self {
            Self::Process => Shape {
                deny: PROCESS_DENIED,
                kept: PROCESS_KEPT,
                all: PROCESS_ALL_ACCESS.0,
                owner_rights: true,
            },
            Self::Thread => Shape {
                deny: THREAD_DENIED,
                kept: THREAD_KEPT,
                all: THREAD_ALL_ACCESS.0,
                owner_rights: true,
            },
        }
    }
}

/// A DACL and the security descriptor that holds it, for `CreateProcessW` (its
/// `lpProcessAttributes` for a [`Target::Process`] and its `lpThreadAttributes` for a
/// [`Target::Thread`]) and for `SetSecurityInfo`. It owns both, so the pointers in what it gives
/// out live as long as it does.
pub(crate) struct Descriptor {
    /// The ACL `SetEntriesInAclW` allocated with `LocalAlloc`. Freed once, when this is dropped.
    acl: Owned<HLOCAL>,
    /// Boxed so that its address stays when this moves: the attributes point at it.
    descriptor: Box<SECURITY_DESCRIPTOR>,
}

impl Descriptor {
    /// The descriptor for `target`, with the DACL of the current user.
    pub(crate) fn new(target: Target) -> io::Result<Self> {
        Self::of(target.shape())
    }

    /// The DACL of `shape` in an absolute descriptor.
    #[allow(
        unsafe_code,
        reason = "the descriptor is initialised in place and given the ACL through Win32 calls"
    )]
    fn of(shape: Shape) -> io::Result<Self> {
        let acl = acl_of(shape)?;
        let mut descriptor = Box::new(SECURITY_DESCRIPTOR::default());
        let pointer = PSECURITY_DESCRIPTOR(ptr::from_mut(&mut *descriptor).cast());
        // SAFETY: `pointer` points at a live, writable `SECURITY_DESCRIPTOR`.
        unsafe { InitializeSecurityDescriptor(pointer, SECURITY_DESCRIPTOR_REVISION) }?;
        // SAFETY: the descriptor was initialised above and `acl` is a valid ACL that this keeps
        // alive for as long as the descriptor.
        unsafe {
            SetSecurityDescriptorDacl(
                pointer,
                true,
                Some((*acl).0.cast::<ACL>().cast_const()),
                false,
            )
        }?;
        Ok(Self { acl, descriptor })
    }

    /// Security attributes that name this descriptor and are not inheritable. They point into
    /// `self`, so they are valid only while `self` lives and is not moved out of its owner.
    pub(crate) fn attributes(&self) -> io::Result<SECURITY_ATTRIBUTES> {
        Ok(SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>())
                .map_err(|_| io::Error::other("attributes too large"))?,
            lpSecurityDescriptor: ptr::from_ref(&*self.descriptor).cast_mut().cast(),
            bInheritHandle: false.into(),
        })
    }

    /// The ACL, for `SetSecurityInfo` and `SetTokenInformation`.
    fn dacl(&self) -> *const ACL {
        (*self.acl).0.cast::<ACL>().cast_const()
    }
}

/// The ACL of `shape`, made from nothing, for the user of this process: the denying entry first,
/// then the OWNER RIGHTS entry, the user and the system. Made from nothing it is the same ACL
/// whatever DACL the object had before, so applying it twice changes nothing.
#[allow(
    unsafe_code,
    reason = "the ACL is built from explicit entries with a Win32 call and owned until it is dropped"
)]
fn acl_of(shape: Shape) -> io::Result<Owned<HLOCAL>> {
    let user = win::token_user_sid()?;
    with_sid(&user, |user| {
        with_sid(SYSTEM_SID, |system| {
            with_sid(OWNER_RIGHTS_SID, |owner| {
                let mut entries = vec![
                    entry(DENY_ACCESS, shape.deny, user, TRUSTEE_IS_USER),
                    entry(GRANT_ACCESS, shape.all & !shape.deny, user, TRUSTEE_IS_USER),
                    entry(GRANT_ACCESS, shape.all, system, TRUSTEE_IS_WELL_KNOWN_GROUP),
                ];
                if shape.owner_rights {
                    entries.insert(
                        1,
                        entry(GRANT_ACCESS, shape.kept, owner, TRUSTEE_IS_WELL_KNOWN_GROUP),
                    );
                }
                let mut acl: *mut ACL = ptr::null_mut();
                // SAFETY: the entries and the SIDs they name outlive the call, there is no old
                // ACL, and `acl` is a live out pointer.
                let status = unsafe { SetEntriesInAclW(Some(&entries), None, &raw mut acl) };
                check(status)?;
                // `SetSecurityInfo` and a descriptor read a null ACL as one that grants everyone
                // everything, so nothing may be set from one. No test reaches this: only a broken
                // `SetEntriesInAclW` that reports success with no result gets here.
                if acl.is_null() {
                    return Err(io::Error::other("no ACL was made"));
                }
                // SAFETY: on success `acl` is an ACL allocated with `LocalAlloc` that only this
                // owns.
                Ok(unsafe { Owned::new(HLOCAL(acl.cast())) })
            })
        })
    })
}

/// One entry of the DACL for the SID `sid`.
fn entry(mode: ACCESS_MODE, rights: u32, sid: PSID, kind: TRUSTEE_TYPE) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: rights,
        grfAccessMode: mode,
        grfInheritance: NO_INHERITANCE,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: ptr::null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: kind,
            // With `TRUSTEE_IS_SID` the field holds the SID itself, not a name.
            ptstrName: PWSTR(sid.0.cast()),
        },
    }
}

/// Denies the user of this process the rights of [`Target::Process`] on this process, and the
/// rights of [`Target::Thread`] on every thread of it that exists now. The same DACL as the one the
/// start gave, so a second call changes nothing: an object that has the DACL already is left as it
/// is (see [`holds`]), because the DACL takes `WRITE_DAC` from the user and setting it again may be
/// refused.
///
/// A thread made after the call has the token's default DACL, which this does not touch.
pub(super) fn deny_user() -> io::Result<()> {
    let process = Descriptor::new(Target::Process)?;
    if !holds(Object::Process(std::process::id()), &process) {
        set_dacl(current_process(), &process)?;
    }
    let thread = Descriptor::new(Target::Thread)?;
    for id in own_thread_ids()? {
        harden_thread(id, &thread)?;
    }
    Ok(())
}

/// An object whose DACL is read: a process or a thread, by its id. It is this process or one of
/// its threads when [`deny_user`] asks, and any process or thread the user may open for
/// `READ_CONTROL` when a test asks about a host it started.
#[derive(Clone, Copy)]
pub(crate) enum Object {
    /// The process with this id.
    Process(u32),
    /// The thread with this id.
    Thread(u32),
}

impl Object {
    /// The kind of descriptor the DACL of this object is made by.
    #[cfg(any(test, feature = "test-fakes"))]
    const fn target(self) -> Target {
        match self {
            Self::Process(_) => Target::Process,
            Self::Thread(_) => Target::Thread,
        }
    }
}

/// Whether `object` has the DACL `descriptor` holds already, by what its entries say: the same
/// entries in the same order, each with the same flags. The flags count: the descriptor's entries
/// have none (`NO_INHERITANCE`), and an entry with any flag is another DACL (`INHERIT_ONLY_ACE`
/// makes the access check skip the entry, so the DACL would grant what this one refuses). That is
/// the state a second [`deny_user`] finds, and the state of a host that was started with the
/// descriptor of the start path. The DACL takes `WRITE_DAC` from the user, so there is nothing to
/// set and the attempt would be refused.
///
/// Any step that fails (no handle with `READ_CONTROL`, an ACL that is not read) answers `false`,
/// which leaves the object to the write that always followed.
fn holds(object: Object, descriptor: &Descriptor) -> bool {
    matches!(compare(object, descriptor), Ok(true))
}

/// What [`holds`] decides, with the error of the step that failed.
fn compare(object: Object, descriptor: &Descriptor) -> io::Result<bool> {
    let want = entries_of(descriptor.dacl())
        .ok_or_else(|| io::Error::other("the descriptor holds no list of entries"))?;
    Ok(read_dacl(object)? == want)
}

/// The entries of the DACL of `object`. The DACL is read through a new handle opened for
/// `READ_CONTROL`, which the user's entry grants, and not through the pseudo handle of the
/// current thread or process, whose rights are not told here.
#[allow(
    unsafe_code,
    reason = "the DACL is read through a Win32 call that allocates a descriptor, freed here"
)]
fn read_dacl(object: Object) -> io::Result<Vec<Ace>> {
    let handle = open_to_read(object)?;
    let mut acl: *mut ACL = ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the handle is open for `READ_CONTROL` and stays open for the call, and both out
    // pointers are live.
    let status = unsafe {
        GetSecurityInfo(
            *handle,
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&raw mut acl),
            None,
            Some(&raw mut descriptor),
        )
    };
    check(status)?;
    // `acl` points into `descriptor`, so it is read before the descriptor is freed.
    let entries = entries_of(acl);
    // SAFETY: the descriptor was allocated by the call above and is freed only here. A failed
    // free leaks one small block, so the result is dropped.
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    entries.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the DACL is no list of allow and deny entries",
        )
    })
}

/// A new handle to `object` that is open for `READ_CONTROL`.
#[allow(
    unsafe_code,
    reason = "the object is opened with a Win32 call and the handle is closed by its owner"
)]
fn open_to_read(object: Object) -> io::Result<Owned<HANDLE>> {
    // SAFETY: both calls take plain values and give a new handle or an error.
    let handle = unsafe {
        match object {
            Object::Process(pid) => OpenProcess(PROCESS_ACCESS_RIGHTS(READ_CONTROL.0), false, pid),
            Object::Thread(id) => OpenThread(THREAD_ACCESS_RIGHTS(READ_CONTROL.0), false, id),
        }
    }?;
    // SAFETY: the handle is new and owned only here; `Owned` closes it.
    Ok(unsafe { Owned::new(handle) })
}

/// The entries of the ACL at `acl`, or `None` for no ACL (a null pointer means that the object has
/// no DACL, which lets everyone in) and for one that holds an entry other than allow and deny.
/// The ACL must be one that the system made or gave for an object, and it must outlive the call.
#[allow(
    unsafe_code,
    reason = "the bytes of an ACL are read through the size its own header holds"
)]
fn entries_of(acl: *const ACL) -> Option<Vec<Ace>> {
    if acl.is_null() {
        return None;
    }
    // SAFETY: `acl` points at an ACL that is valid for as many bytes as its header says (the
    // system made it, or gave it for an object) and that stays alive for this read.
    let bytes = unsafe { slice::from_raw_parts(acl.cast::<u8>(), usize::from((*acl).AclSize)) };
    dacl::parse(bytes)
}

/// The pseudo handle of this process: it has every right and needs no closing.
#[allow(
    unsafe_code,
    reason = "GetCurrentProcess takes no argument and returns a pseudo handle"
)]
fn current_process() -> HANDLE {
    // SAFETY: the call has no argument that can be wrong.
    unsafe { GetCurrentProcess() }
}

/// Sets the DACL of `descriptor` on the kernel object `handle` (it must be open for `WRITE_DAC`).
#[allow(
    unsafe_code,
    reason = "the DACL of a kernel object is set through a Win32 call"
)]
fn set_dacl(handle: HANDLE, descriptor: &Descriptor) -> io::Result<()> {
    // SAFETY: `handle` is open for `WRITE_DAC` and the ACL lives as long as `descriptor`, which
    // outlives the call.
    let status = unsafe {
        SetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(descriptor.dacl()),
            None,
        )
    };
    check(status)
}

/// Gives thread `id` of this process the thread DACL `descriptor` holds. A thread that has it
/// already is left as it is ([`holds`]); the rest are written ([`write_thread`]).
fn harden_thread(id: u32, descriptor: &Descriptor) -> io::Result<()> {
    if holds(Object::Thread(id), descriptor) {
        return Ok(());
    }
    write_thread(id, descriptor)
}

/// Sets the thread DACL on thread `id` of this process.
///
/// A thread that ended since the snapshot is not a failure. Every other failure is one, a refusal
/// of `WRITE_DAC` included, and it is the access-denied error: [`harden_thread`] has left a thread
/// that has the DACL alone ([`holds`]), so a thread that refuses the write has another DACL, and
/// no refusal of a right, alone or together with others, shows that this process hardened it.
#[allow(
    unsafe_code,
    reason = "a thread is opened, its DACL set and its handle closed through Win32 calls"
)]
fn write_thread(id: u32, descriptor: &Descriptor) -> io::Result<()> {
    // SAFETY: the call takes plain values.
    if id == unsafe { GetCurrentThreadId() } {
        // SAFETY: the pseudo handle of this thread has every right and needs no closing.
        return set_dacl(unsafe { GetCurrentThread() }, descriptor);
    }
    // `WRITE_DAC` and `READ_CONTROL` are standard rights, valid for every kind of object.
    // `READ_CONTROL` is there because setting a DACL may read the old descriptor first.
    let open_for_dacl = THREAD_ACCESS_RIGHTS(WRITE_DAC.0 | READ_CONTROL.0);
    // SAFETY: the call takes plain values and gives a new handle or an error.
    match unsafe { OpenThread(open_for_dacl, false, id) } {
        Ok(handle) => {
            // SAFETY: the handle is new and owned only here; `Owned` closes it.
            let handle = unsafe { Owned::new(handle) };
            set_dacl(*handle, descriptor)
        }
        Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => Ok(()),
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Err(
            io::Error::from_raw_os_error(ERROR_ACCESS_DENIED.0.cast_signed()),
        ),
        Err(e) => Err(e.into()),
    }
}

/// The ids of the threads of this process that exist now, from a snapshot of the system's threads.
/// A thread may end before the id is used.
#[allow(
    unsafe_code,
    reason = "the threads are listed through a ToolHelp snapshot, which is closed after use"
)]
pub(crate) fn own_thread_ids() -> io::Result<Vec<u32>> {
    // SAFETY: the call takes plain values and gives a new handle or an error.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }?;
    // SAFETY: the handle is new and owned only here; `Owned` closes it.
    let snapshot = unsafe { Owned::new(snapshot) };
    let mut entry = THREADENTRY32 {
        dwSize: u32::try_from(size_of::<THREADENTRY32>())
            .map_err(|_| io::Error::other("thread entry too large"))?,
        ..THREADENTRY32::default()
    };
    let own = std::process::id();
    let mut ids = Vec::new();
    // SAFETY: the snapshot is open and `entry` is a live out pointer with its size set.
    let mut next = unsafe { Thread32First(*snapshot, &raw mut entry) };
    loop {
        match next {
            Ok(()) => {
                if entry.th32OwnerProcessID == own {
                    ids.push(entry.th32ThreadID);
                }
                // SAFETY: as for `Thread32First`.
                next = unsafe { Thread32Next(*snapshot, &raw mut entry) };
            }
            // The list ended.
            Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(ids),
            Err(e) => return Err(e.into()),
        }
    }
}

/// Whether `object` has the DACL that [`deny_user`] sets on it, or the error of the step that could
/// not tell. For the trace of the tests, which prints what each step of a second call finds.
#[cfg(any(test, feature = "test-fakes"))]
pub(crate) fn holds_now(object: Object) -> io::Result<bool> {
    compare(object, &Descriptor::new(object.target())?)
}

/// What [`deny_user`] does to this process when it does not look first: the write of the process
/// DACL through the pseudo handle. For the trace of the tests.
#[cfg(any(test, feature = "test-fakes"))]
pub(crate) fn write_process() -> io::Result<()> {
    set_dacl(current_process(), &Descriptor::new(Target::Process)?)
}

/// What [`deny_user`] does to thread `id` when it does not look first: [`write_thread`]. For the
/// trace of the tests.
#[cfg(any(test, feature = "test-fakes"))]
pub(crate) fn rewrite_thread(id: u32) -> io::Result<()> {
    write_thread(id, &Descriptor::new(Target::Thread)?)
}

/// Gives the calling thread a DACL that is not the one [`deny_user`] sets, to see what a call of
/// `deny_user` makes of a thread it did not harden. Both variants deny `THREAD_SET_CONTEXT` and
/// grant `THREAD_SUSPEND_RESUME`, so the thread can be suspended.
///
/// - With `refuse_rewrite` the DACL also denies `WRITE_DAC` and `WRITE_OWNER` and has an OWNER
///   RIGHTS entry, so no one can rewrite it: it refuses `WRITE_DAC` and `THREAD_SET_CONTEXT` and
///   grants `THREAD_SUSPEND_RESUME`.
/// - Without it the user's entry grants `WRITE_DAC`, so `deny_user` can rewrite the DACL.
///
/// The change cannot be taken back in the first variant. Call it from a thread of a helper process
/// that no other test shares.
#[cfg(any(test, feature = "test-fakes"))]
#[allow(
    unsafe_code,
    reason = "the pseudo handle of the calling thread is taken through a Win32 call"
)]
pub(crate) fn set_foreign_thread_dacl(refuse_rewrite: bool) -> io::Result<()> {
    let mut shape = Target::Thread.shape();
    shape.deny = THREAD_SET_CONTEXT.0;
    shape.owner_rights = false;
    if refuse_rewrite {
        shape.deny |= WRITE_DAC.0 | WRITE_OWNER.0;
        shape.owner_rights = true;
    }
    let descriptor = Descriptor::of(shape)?;
    // SAFETY: the pseudo handle of this thread has every right and needs no closing.
    set_dacl(unsafe { GetCurrentThread() }, &descriptor)
}

/// The DACL `object` has, in words (see [`words_of`]), or `unreadable` and the error number. For
/// the trace of the tests.
#[cfg(any(test, feature = "test-fakes"))]
pub(crate) fn dacl_words(object: Object) -> String {
    match read_dacl(object) {
        Ok(entries) => words_of(&entries),
        Err(e) => match e.raw_os_error() {
            Some(code) => format!("unreadable{code:#010x}"),
            None => "unreadable-not-an-acl".to_owned(),
        },
    }
}

/// The DACL [`deny_user`] would set on `object`, in words (see [`words_of`]): what the entries of
/// the descriptor say, to put beside what the object has. For the trace of the tests.
#[cfg(any(test, feature = "test-fakes"))]
pub(crate) fn want_words(object: Object) -> String {
    match Descriptor::new(object.target()) {
        Ok(descriptor) => entries_of(descriptor.dacl())
            .map_or_else(|| "no-entries".to_owned(), |entries| words_of(&entries)),
        Err(e) => format!("error{:#010x}", e.raw_os_error().unwrap_or(0)),
    }
}

/// Entries in words, one each, joined by semicolons (a comma and a space already separate other
/// fields of the trace): `D` or `A` (deny or allow), the rights in hexadecimal, who it is for
/// (`user`, `system`, `owner-rights` or `other`, never a SID) and the flags of the entry as
/// `flags0x..` (`flags0x00` for every entry `harden_host` sets).
#[cfg(any(test, feature = "test-fakes"))]
fn words_of(entries: &[Ace]) -> String {
    let user = win::token_user_sid().unwrap_or_default();
    let words: Vec<String> = entries
        .iter()
        .map(|ace| {
            let kind = if ace.kind == dacl::DENIED { 'D' } else { 'A' };
            let sid =
                win::sid_to_string(PSID(ace.sid.as_ptr().cast_mut().cast())).unwrap_or_default();
            let whose = if sid == user {
                "user"
            } else if sid == SYSTEM_SID {
                "system"
            } else if sid == OWNER_RIGHTS_SID {
                "owner-rights"
            } else {
                "other"
            };
            format!("{kind}:{:#010x}:{whose}:flags{:#04x}", ace.mask, ace.flags)
        })
        .collect();
    words.join(";")
}

/// Makes the token default DACL of this process one that denies the user [`Target::Thread`]'s
/// denied rights, which every thread made from now on takes unless it is made with a descriptor of
/// its own. With `full` the DACL is the whole thread DACL (the OWNER RIGHTS entry and the deny of
/// `WRITE_DAC` and `WRITE_OWNER` too); without it, only the denial of `THREAD_SET_CONTEXT` and
/// `THREAD_SUSPEND_RESUME`.
///
/// **A measured upgrade, not a shipped one.** The token default DACL belongs to every object the
/// process makes without a descriptor of its own, not to threads alone, and the child processes
/// have it as well: `THREAD_SUSPEND_RESUME` (`0x02`) is `FILE_WRITE_DATA` and `THREAD_SET_CONTEXT`
/// (`0x10`) is `FILE_WRITE_EA` on a pipe, so this may keep a pipe's client from opening it for
/// writing. `harden_host` does not call it. A test calls it in a process of its own and reports
/// what still works afterwards.
#[cfg(any(test, feature = "test-fakes"))]
#[allow(
    unsafe_code,
    reason = "the token of this process is opened, given a default DACL and closed through Win32 calls"
)]
pub(crate) fn restrict_new_threads(full: bool) -> io::Result<()> {
    use ::windows::Win32::Security::{
        SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_DEFAULT_DACL, TokenDefaultDacl,
    };
    use ::windows::Win32::System::Threading::OpenProcessToken;

    let mut shape = Target::Thread.shape();
    if !full {
        shape.deny = THREAD_SET_CONTEXT.0 | THREAD_SUSPEND_RESUME.0;
        shape.owner_rights = false;
    }
    let descriptor = Descriptor::of(shape)?;
    let mut token = HANDLE::default();
    // SAFETY: `token` is a live out pointer.
    unsafe { OpenProcessToken(current_process(), TOKEN_ADJUST_DEFAULT, &raw mut token) }?;
    // SAFETY: the handle is new and owned only here; `Owned` closes it.
    let token = unsafe { Owned::new(token) };
    let information = TOKEN_DEFAULT_DACL {
        DefaultDacl: descriptor.dacl().cast_mut(),
    };
    let size = u32::try_from(size_of::<TOKEN_DEFAULT_DACL>())
        .map_err(|_| io::Error::other("token information too large"))?;
    // SAFETY: the token is open for `TOKEN_ADJUST_DEFAULT`; `information` points at a valid ACL
    // that the descriptor keeps alive, and both outlive the call, which copies the ACL.
    unsafe {
        SetTokenInformation(
            *token,
            TokenDefaultDacl,
            ptr::from_ref(&information).cast(),
            size,
        )
    }?;
    Ok(())
}

/// The error of a call that answers with a Win32 error code.
fn check(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status.0.cast_signed()))
    }
}
