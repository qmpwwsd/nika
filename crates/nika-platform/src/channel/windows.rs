//! The Windows side of the channel: a named pipe only the user can open, that refuses remote
//! clients (rule 10).
//!
//! Every pipe handle, server and client, is opened with `FILE_FLAG_OVERLAPPED` and held as an
//! `OwnedHandle`, never wrapped in `std::fs::File` (std aborts on an overlapped handle). That is
//! what makes a read timeout possible: each read, write and `ConnectNamedPipe` is its own
//! overlapped operation with its own event, started and driven to its end by `run_overlapped`.
//!
//! The safety rule of that function, which every `// SAFETY:` below leans on: an `OVERLAPPED`
//! and the buffer an operation uses stay alive until the operation has ended, on every path. The
//! function returns only after it has seen the operation complete, or has cancelled it and
//! waited for the cancellation to complete.
//!
//! This module compiles on every CI run but its tests run only on Windows.

use std::ffi::c_void;
use std::io;
use std::iter;
use std::mem::size_of;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED,
    ERROR_SEM_TIMEOUT, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    WIN32_ERROR,
};
use ::windows::Win32::Security::{
    ACL, InitializeSecurityDescriptor, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
    SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SetSecurityDescriptorControl,
    SetSecurityDescriptorDacl, TOKEN_QUERY,
};
use ::windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT, WriteFile,
};
use ::windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use ::windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    NAMED_PIPE_MODE, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
};
use ::windows::Win32::System::Threading::{
    CreateEventW, INFINITE, OpenProcessToken, WaitForSingleObject,
};
use ::windows::core::PCWSTR;

use super::{Accepted, ChannelError, Conn as PublicConn, PeerCred, wait_millis};
use crate::private_fs::{user_only_acl, with_sid};
use crate::procinfo::{PinnedPeer, ProcError, ProcessHandle, clock_now};
use crate::user::{Owner, win};

/// Every pipe name starts with this, so a name can never reach a file.
const PIPE_PREFIX: &str = r"\\.\pipe\";

/// The size of the in and out buffers of a pipe instance.
const BUFFER_BYTES: u32 = 64 * 1024;

/// The most bytes one read or write asks the OS for (a larger buffer is served in pieces).
const MAX_IO: usize = 1 << 20;

/// How long a client waits for a pipe instance that is busy, in all.
const CONNECT_BUDGET: Duration = Duration::from_secs(2);

/// The revision a security descriptor is initialised with (`SECURITY_DESCRIPTOR_REVISION`).
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

/// Why a bind failed: the name is taken, which the S19 fallback answers, or anything else.
#[derive(Debug)]
pub(super) enum BindError {
    /// Another pipe instance holds the name (`ERROR_ACCESS_DENIED` or `ERROR_PIPE_BUSY`).
    NameTaken(io::ErrorKind),
    /// Any other failure.
    Other(ChannelError),
}

impl From<BindError> for ChannelError {
    fn from(e: BindError) -> Self {
        match e {
            BindError::NameTaken(kind) => Self::Io(kind),
            BindError::Other(e) => e,
        }
    }
}

/// The open mode and the pipe mode of a pipe instance. The first instance of a name is made with
/// `FILE_FLAG_FIRST_PIPE_INSTANCE`, which fails when any instance of the name exists; later
/// instances of the same listener are made without it. Every instance is a duplex, overlapped
/// byte pipe that waits, and refuses clients from other machines.
///
/// Windows does not report the "reject remote clients" flag back (`GetNamedPipeInfo` knows only
/// the end and the type), so the tests assert this function.
pub(super) fn pipe_flags(first: bool) -> (FILE_FLAGS_AND_ATTRIBUTES, NAMED_PIPE_MODE) {
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    (open_mode, pipe_mode)
}

/// A named pipe that keeps one instance waiting for the next client.
#[derive(Debug)]
pub(super) struct Listener {
    /// The pipe name, UTF-16 and NUL-terminated.
    name: Vec<u16>,
    /// The SID of the user the pipe is made for, in its string form.
    sid: String,
    /// The instance that waits for the next client, when there is one.
    waiting: Mutex<Option<OwnedHandle>>,
}

impl Listener {
    /// Binds exactly `name`: the first instance, which fails when any instance of the name
    /// exists.
    pub(super) fn bind(name: &str) -> Result<Self, BindError> {
        let wide = pipe_name_wide(name).map_err(other)?;
        let sid = win::token_user_sid().map_err(other)?;
        match create_instance(&wide, &sid, true) {
            Ok(first) => Ok(Self {
                name: wide,
                sid,
                waiting: Mutex::new(Some(first)),
            }),
            Err(e) if is_code(&e, ERROR_ACCESS_DENIED) || is_code(&e, ERROR_PIPE_BUSY) => {
                Err(BindError::NameTaken(e.kind()))
            }
            Err(e) => Err(other(e)),
        }
    }

    pub(super) fn accept(&self) -> Result<Accepted, ChannelError> {
        let instance = match self.take_waiting() {
            Some(instance) => instance,
            None => create_instance(&self.name, &self.sid, false)?,
        };
        if let Err(e) = connect(&instance) {
            self.recycle(instance);
            return Err(e.into());
        }
        let at = clock_now();
        // The next instance exists before this call returns, so the name is never free between
        // two clients. When it cannot be made, this client is let go and its instance waits
        // again: the name stays served.
        match create_instance(&self.name, &self.sid, false) {
            Ok(next) => self.put_back(next),
            Err(e) => {
                self.recycle(instance);
                return Err(e.into());
            }
        }
        // A client whose process cannot be read is dropped here, the connection with it; the
        // listener is untouched.
        let conn = Conn::new(instance, true);
        let pin = PinnedPeer::of_pipe(conn.handle.as_handle(), at)
            .map_err(|e| ChannelError::Peer(e.kind()))?;
        let pid = pin.pid();
        // The user is read from the pinned process, not by opening the id again.
        let owner = owner_of_process(pin.process()).map_err(|e| ChannelError::Peer(e.kind()))?;
        Ok(Accepted {
            conn: PublicConn(conn),
            peer: PeerCred { pid, owner },
            at,
            pin,
        })
    }

    /// A pipe has no file.
    #[allow(
        clippy::unused_self,
        reason = "same signature as the Unix side, which names its socket file"
    )]
    pub(super) fn local_identity(&self) -> Option<crate::private_fs::FileId> {
        None
    }

    fn take_waiting(&self) -> Option<OwnedHandle> {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Makes `instance` the waiting one. When another is waiting already (two threads accept),
    /// the extra one is closed.
    fn put_back(&self, instance: OwnedHandle) {
        let mut slot = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(instance);
        }
    }

    /// Lets go of the client on `instance` and keeps the instance for the next one.
    fn recycle(&self, instance: OwnedHandle) {
        disconnect(&instance);
        self.put_back(instance);
    }
}

/// One end of a connection: an overlapped pipe handle, and the read and write timeouts and the
/// shutdown it shares with its clones.
#[derive(Debug)]
pub(super) struct Conn {
    /// The pipe end; the Windows tests read its flags and its DACL back from the OS.
    pub(super) handle: OwnedHandle,
    /// Whether this is the end a listener accepted, which a shutdown disconnects.
    server: bool,
    /// Set by a shutdown, and then every operation answers `NotConnected`.
    closed: Arc<AtomicBool>,
    /// The milliseconds a read waits, `INFINITE` for no limit.
    read_timeout: Arc<AtomicU32>,
    /// The milliseconds a write waits, `INFINITE` for no limit.
    write_timeout: Arc<AtomicU32>,
}

/// `timeout` as the milliseconds of the wait of an operation; `None` is `INFINITE`.
fn limit_millis(timeout: Option<Duration>) -> io::Result<u32> {
    match timeout {
        None => Ok(INFINITE),
        Some(timeout) if timeout.is_zero() => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot set a timeout of zero",
        )),
        Some(timeout) => Ok(wait_millis(timeout)),
    }
}

impl Conn {
    fn new(handle: OwnedHandle, server: bool) -> Self {
        Self {
            handle,
            server,
            closed: Arc::default(),
            read_timeout: Arc::new(AtomicU32::new(INFINITE)),
            write_timeout: Arc::new(AtomicU32::new(INFINITE)),
        }
    }

    /// Connects to the pipe `name`. A busy pipe (every instance has a client) is waited for, 2 s
    /// in all.
    pub(super) fn connect(name: &str) -> Result<Self, ChannelError> {
        let wide = pipe_name_wide(name)?;
        let started = Instant::now();
        loop {
            match open_client(&wide) {
                Ok(handle) => return Ok(Self::new(handle, false)),
                Err(e) if is_code(&e, ERROR_FILE_NOT_FOUND) => {
                    return Err(ChannelError::NotRunning);
                }
                Err(e) if is_code(&e, ERROR_PIPE_BUSY) => {
                    let left = CONNECT_BUDGET
                        .checked_sub(started.elapsed())
                        .filter(|left| !left.is_zero())
                        .ok_or(ChannelError::Io(io::ErrorKind::TimedOut))?;
                    wait_for_instance(&wide, left)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    pub(super) fn server_peer(&self) -> Result<(u32, Owner), ChannelError> {
        self.peer(server_pid).map(|(pid, _, owner)| (pid, owner))
    }

    /// The process `pid_of` names on this handle, a handle to it, and its user, both read from
    /// that one handle.
    fn peer(
        &self,
        pid_of: fn(HANDLE) -> io::Result<u32>,
    ) -> Result<(u32, ProcessHandle, Owner), ChannelError> {
        let peer = |e: io::Error| ChannelError::Peer(e.kind());
        let pid = pid_of(raw(&self.handle)).map_err(peer)?;
        // A pid of 0 names no process.
        if pid == 0 {
            return Err(ChannelError::Peer(io::ErrorKind::InvalidData));
        }
        let process = ProcessHandle::open(pid).map_err(|e| ChannelError::Peer(kind_of(e)))?;
        let owner = owner_of_process(&process).map_err(peer)?;
        Ok((pid, process, owner))
    }

    pub(super) fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            handle: self.handle.try_clone()?,
            server: self.server,
            closed: Arc::clone(&self.closed),
            read_timeout: Arc::clone(&self.read_timeout),
            write_timeout: Arc::clone(&self.write_timeout),
        })
    }

    /// The timeout is shared with every clone.
    pub(super) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout
            .store(limit_millis(timeout)?, Ordering::Relaxed);
        Ok(())
    }

    /// The timeout is shared with every clone.
    pub(super) fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout
            .store(limit_millis(timeout)?, Ordering::Relaxed);
        Ok(())
    }

    /// Marks the connection shut down first, then ends what is pending: the server's end is
    /// disconnected, the client's has the pending calls of every clone cancelled. An operation
    /// that starts in between sees the mark once it is pending and cancels itself.
    #[allow(clippy::unnecessary_wraps, reason = "same signature as the Unix side")]
    pub(super) fn shutdown(&self) -> io::Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        if self.server {
            disconnect(&self.handle);
        } else {
            cancel_all(&self.handle);
        }
        Ok(())
    }

    /// `NotConnected` once this end was shut down.
    fn check_open(&self) -> io::Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::NotConnected.into());
        }
        Ok(())
    }

    /// Reads at most `buf.len()` bytes. The end of the stream (the other end closed or shut the
    /// connection down) is `Ok(0)`; a wait of the read timeout is `TimedOut`.
    #[allow(
        unsafe_code,
        reason = "ReadFile fills the caller's buffer through an overlapped operation"
    )]
    pub(super) fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.check_open()?;
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(MAX_IO);
        let buf = &mut buf[..len];
        let pipe = raw(&self.handle);
        let timeout = self.read_timeout.load(Ordering::Relaxed);
        let done = run_overlapped(pipe, timeout, &self.closed, |overlapped| {
            // SAFETY: `pipe` is borrowed from `self.handle`, open for the whole call. `buf` and
            // the `OVERLAPPED` that `run_overlapped` passes in stay alive until the operation has
            // ended: `run_overlapped` returns only after it has seen it complete, or has
            // cancelled it and waited for that to complete, so no exit path leaves it running.
            unsafe { ReadFile(pipe, Some(&mut *buf), None, Some(overlapped)) }
        });
        match done {
            Ok(bytes) => count(bytes),
            // This end was shut down while the read ran, however the OS then ended it.
            Err(e) => self.check_open().and_then(|()| {
                // The other end closed, or disconnected the pipe: the end of the stream.
                if is_code(&e, ERROR_BROKEN_PIPE) || is_code(&e, ERROR_PIPE_NOT_CONNECTED) {
                    Ok(0)
                } else {
                    Err(e)
                }
            }),
        }
    }

    /// Writes at most `buf.len()` bytes. A wait of the write timeout cancels the write, as for a
    /// read, and is `TimedOut`.
    #[allow(
        unsafe_code,
        reason = "WriteFile reads the caller's buffer through an overlapped operation"
    )]
    pub(super) fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.check_open()?;
        if buf.is_empty() {
            return Ok(0);
        }
        let buf = &buf[..buf.len().min(MAX_IO)];
        let pipe = raw(&self.handle);
        let timeout = self.write_timeout.load(Ordering::Relaxed);
        let done = run_overlapped(pipe, timeout, &self.closed, |overlapped| {
            // SAFETY: as for `ReadFile` in `read`: `buf`, the `OVERLAPPED` and the handle outlive
            // the operation, which `run_overlapped` waits out on every path.
            unsafe { WriteFile(pipe, Some(buf), None, Some(overlapped)) }
        });
        match done {
            Ok(bytes) => count(bytes),
            Err(e) => self.check_open().and(Err(e)),
        }
    }

    /// A pipe write is handed to the OS when `write` returns, and the other end can read it even
    /// after this end has closed; nothing is buffered here.
    #[allow(
        clippy::unused_self,
        clippy::unnecessary_wraps,
        reason = "same signature as the Unix side"
    )]
    pub(super) fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A byte count from the OS as a `usize`.
fn count(bytes: u32) -> io::Result<usize> {
    usize::try_from(bytes).map_err(|_| io::Error::other("byte count too large"))
}

/// The handle of an owned pipe or event, for the calls that take a `HANDLE`.
fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// Takes ownership of a handle the OS just gave.
#[allow(
    unsafe_code,
    reason = "an owned handle is made from the raw handle a Win32 call returned"
)]
fn own(handle: HANDLE) -> OwnedHandle {
    // SAFETY: `handle` was returned by a successful call a moment ago, is valid, and nothing else
    // owns or closes it.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

/// `e` is the Win32 error `code`.
fn is_code(e: &io::Error, code: WIN32_ERROR) -> bool {
    i32::try_from(code.0).is_ok_and(|code| e.raw_os_error() == Some(code))
}

/// A failure that is not "the name is taken".
fn other(e: io::Error) -> BindError {
    BindError::Other(e.into())
}

/// `name` as a NUL-terminated UTF-16 string, when it is a pipe name: it starts with `\\.\pipe\`,
/// has something after that and holds no NUL. Anything else, a file path included, is refused.
fn pipe_name_wide(name: &str) -> io::Result<Vec<u16>> {
    let prefix = name
        .get(..PIPE_PREFIX.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(PIPE_PREFIX));
    if !prefix || name.len() == PIPE_PREFIX.len() || name.contains('\0') {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    Ok(name.encode_utf16().chain(iter::once(0)).collect())
}

/// A manual-reset event that is not set. It is manual-reset because `GetOverlappedResult` waits
/// on it again after a wait has seen it set.
#[allow(
    unsafe_code,
    reason = "CreateEventW takes a null name and null attributes"
)]
fn new_event() -> io::Result<OwnedHandle> {
    // SAFETY: no pointer is passed but two nulls.
    let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?;
    Ok(own(event))
}

/// Runs one overlapped operation on `pipe` to its end and gives the bytes it moved.
///
/// `start` issues the operation with the `OVERLAPPED` it is given. When that returns pending, this
/// waits `timeout_ms` for the event, unless `closed` is set: a shutdown that came before the
/// operation was pending cancelled nothing. When `closed` is set, or the wait times out or
/// fails, it cancels exactly that
/// operation (`CancelIoEx` with its own `OVERLAPPED`: the pipe's clones share one file object, and
/// a cancel of everything would cancel their operations too) and waits for it to end.
/// `GetOverlappedResult` with `wait` set is the last call on every path where the operation was
/// started, so the `OVERLAPPED`, the event and the buffer in `start` are never released while the
/// OS can still write to them. If a cancel is refused and the operation never ends, this blocks;
/// that is the price of never leaving it running.
///
/// Bytes that arrive while a timed-out read is cancelled are returned, not lost. A timeout that
/// cancelled the operation is `TimedOut`.
#[allow(
    unsafe_code,
    reason = "the wait, the cancel and the result are Win32 calls on an OVERLAPPED this function owns"
)]
fn run_overlapped(
    pipe: HANDLE,
    timeout_ms: u32,
    closed: &AtomicBool,
    start: impl FnOnce(*mut OVERLAPPED) -> ::windows::core::Result<()>,
) -> io::Result<u32> {
    let event = new_event()?;
    let mut overlapped = OVERLAPPED {
        hEvent: raw(&event),
        ..OVERLAPPED::default()
    };
    let mut cancelled_by_timeout = false;
    match start(&raw mut overlapped) {
        // It completed at once; its result is read below.
        Ok(()) => {}
        Err(e) => {
            let e = io::Error::from(e);
            if !is_code(&e, ERROR_IO_PENDING) {
                // It never started: nothing is pending and nothing is left to wait for.
                return Err(e);
            }
            // SAFETY: `event` is a live event handle owned by this frame.
            let waited = (!closed.load(Ordering::SeqCst))
                .then(|| unsafe { WaitForSingleObject(raw(&event), timeout_ms) });
            if waited != Some(WAIT_OBJECT_0) {
                cancelled_by_timeout = waited == Some(WAIT_TIMEOUT);
                // SAFETY: `pipe` is open for the call, and `overlapped` is this frame's own and
                // alive. The result is not needed: when the operation had completed already the
                // cancel finds nothing, and `GetOverlappedResult` below says how it ended.
                let _ = unsafe { CancelIoEx(pipe, Some(&raw const overlapped)) };
            }
        }
    }
    let mut moved = 0_u32;
    // SAFETY: `pipe` is open for the call, `overlapped` is alive and started on `pipe`, `moved`
    // is a live out pointer. With `wait` set this returns only after the operation has ended, so
    // it is the point from which the `OVERLAPPED` and the buffer may be released.
    let result = unsafe { GetOverlappedResult(pipe, &raw const overlapped, &raw mut moved, true) };
    match result {
        Ok(()) => Ok(moved),
        Err(e) => {
            let e = io::Error::from(e);
            if cancelled_by_timeout && is_code(&e, ERROR_OPERATION_ABORTED) {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            } else {
                Err(e)
            }
        }
    }
}

/// Waits for a client on the server instance `instance`. A client that connected before this call
/// (`ERROR_PIPE_CONNECTED`) counts, and so does one that connected and has gone again
/// (`ERROR_NO_DATA`): the read of its process that follows tells whether it can still be known.
#[allow(
    unsafe_code,
    reason = "ConnectNamedPipe starts an overlapped operation on an OVERLAPPED run_overlapped owns"
)]
fn connect(instance: &OwnedHandle) -> io::Result<()> {
    let pipe = raw(instance);
    // Nothing shuts a waiting instance down.
    let never = AtomicBool::new(false);
    let done = run_overlapped(pipe, INFINITE, &never, |overlapped| {
        // SAFETY: `pipe` is borrowed from `instance`, open for the whole call; the `OVERLAPPED`
        // outlives the operation, which `run_overlapped` waits out on every path.
        unsafe { ConnectNamedPipe(pipe, Some(overlapped)) }
    });
    match done {
        Ok(_) => Ok(()),
        Err(e) if is_code(&e, ERROR_PIPE_CONNECTED) || is_code(&e, ERROR_NO_DATA) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Cancels every pending operation on the file object of `handle`, those of its clones among
/// them. That there is none to cancel (`ERROR_NOT_FOUND`) is as good.
#[allow(
    unsafe_code,
    reason = "CancelIoEx with no OVERLAPPED takes the pipe handle and nothing else"
)]
fn cancel_all(handle: &OwnedHandle) {
    // SAFETY: the handle is borrowed from `handle`, open for the call.
    let _ = unsafe { CancelIoEx(raw(handle), None) };
}

/// Ends the connection on `instance`, which can then wait for a client again. Its pending
/// operations complete with an error. A failure changes nothing: the next `ConnectNamedPipe`
/// reports it, and a connection that was shut down answers `NotConnected` all the same.
#[allow(
    unsafe_code,
    reason = "DisconnectNamedPipe takes the pipe handle and nothing else"
)]
fn disconnect(instance: &OwnedHandle) {
    // SAFETY: the handle is borrowed from `instance`, open for the call.
    let _ = unsafe { DisconnectNamedPipe(raw(instance)) };
}

/// Makes one more instance of the pipe `name` for the user `sid`: a duplex, overlapped byte
/// pipe with the user-only DACL that refuses remote clients, with as many instances as clients.
#[allow(
    unsafe_code,
    reason = "CreateNamedPipeW takes the name and the security attributes as raw pointers"
)]
fn create_instance(name: &[u16], sid: &str, first: bool) -> io::Result<OwnedHandle> {
    let (open_mode, pipe_mode) = pipe_flags(first);
    with_user_only_security(sid, |attributes| {
        // SAFETY: `name` is NUL-terminated UTF-16 and `attributes` points at a live
        // `SECURITY_ATTRIBUTES` with a live descriptor; both outlive the call, which copies them.
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                open_mode,
                pipe_mode,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER_BYTES,
                BUFFER_BYTES,
                0,
                Some(ptr::from_ref(attributes)),
            )
        };
        if handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        Ok(own(handle))
    })
}

/// Runs `f` with security attributes whose descriptor has a protected DACL with one entry: full
/// access for the user `sid_text` (a SID in its string form). The SID, the ACL and the descriptor
/// live until `f` returns.
fn with_user_only_security<T>(
    sid_text: &str,
    f: impl FnOnce(&SECURITY_ATTRIBUTES) -> io::Result<T>,
) -> io::Result<T> {
    with_sid(sid_text, |sid| with_security_of_sid(sid, f))
}

/// The part of [`with_user_only_security`] that needs the SID.
#[allow(
    unsafe_code,
    reason = "the security descriptor is initialised and filled in place with Win32 calls"
)]
fn with_security_of_sid<T>(
    sid: PSID,
    f: impl FnOnce(&SECURITY_ATTRIBUTES) -> io::Result<T>,
) -> io::Result<T> {
    let acl = user_only_acl(sid)?;
    let mut descriptor = SECURITY_DESCRIPTOR::default();
    let descriptor_ptr = PSECURITY_DESCRIPTOR((&raw mut descriptor).cast::<c_void>());
    // SAFETY: `descriptor_ptr` points at a live, writable `SECURITY_DESCRIPTOR`.
    unsafe { InitializeSecurityDescriptor(descriptor_ptr, SECURITY_DESCRIPTOR_REVISION) }?;
    // SAFETY: the descriptor was initialised above; `acl` holds a valid ACL (4-aligned) that
    // outlives `f`, which is the last use of the descriptor.
    unsafe {
        SetSecurityDescriptorDacl(
            descriptor_ptr,
            true,
            Some(acl.as_ptr().cast::<ACL>()),
            false,
        )
    }?;
    // SAFETY: the descriptor was initialised above. A protected DACL takes nothing from a parent.
    unsafe { SetSecurityDescriptorControl(descriptor_ptr, SE_DACL_PROTECTED, SE_DACL_PROTECTED) }?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>())
            .map_err(|_| io::Error::other("attributes too large"))?,
        lpSecurityDescriptor: descriptor_ptr.0,
        bInheritHandle: false.into(),
    };
    f(&attributes)
}

/// Opens the client end of the pipe `name`: duplex, overlapped, and at the identification level,
/// so a server that squats the name can tell who connects but never act as that user.
#[allow(
    unsafe_code,
    reason = "CreateFileW takes the pipe name as a raw pointer"
)]
fn open_client(name: &[u16]) -> io::Result<OwnedHandle> {
    let access = GENERIC_READ.0 | GENERIC_WRITE.0;
    let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
    // SAFETY: `name` is NUL-terminated UTF-16 that outlives the call; every other pointer is null.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            access,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            flags,
            None,
        )
    }?;
    Ok(own(handle))
}

/// Waits up to `left` for an instance of the pipe `name` to be free. A timeout, or a pipe that
/// has gone, is not an error here: the open that follows says what is the case.
#[allow(
    unsafe_code,
    reason = "WaitNamedPipeW takes the pipe name as a raw pointer"
)]
fn wait_for_instance(name: &[u16], left: Duration) -> Result<(), ChannelError> {
    // SAFETY: `name` is NUL-terminated UTF-16 that outlives the call.
    let free = unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), wait_millis(left)) };
    if free.as_bool() {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if is_code(&e, ERROR_SEM_TIMEOUT) || is_code(&e, ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(e.into())
    }
}

/// The process id of the server of the client handle `pipe`.
#[allow(
    unsafe_code,
    reason = "GetNamedPipeServerProcessId fills an integer this function owns"
)]
fn server_pid(pipe: HANDLE) -> io::Result<u32> {
    let mut pid = 0_u32;
    // SAFETY: `pipe` is a pipe handle that the caller keeps open, and `pid` is a live out pointer.
    unsafe { GetNamedPipeServerProcessId(pipe, &raw mut pid) }?;
    Ok(pid)
}

/// What a failed process lookup is as an error of the channel.
fn kind_of(e: ProcError) -> io::ErrorKind {
    match e {
        ProcError::Gone => io::ErrorKind::NotFound,
        ProcError::Denied => io::ErrorKind::PermissionDenied,
        ProcError::Unreadable => io::ErrorKind::Other,
    }
}

/// The user `process` runs as, read from its token.
#[allow(
    unsafe_code,
    reason = "the token of a process is opened and owned through Win32 calls"
)]
fn owner_of_process(process: &ProcessHandle) -> io::Result<Owner> {
    let mut token = HANDLE::default();
    // SAFETY: `process` is open for the call, and `token` is a live out pointer.
    unsafe { OpenProcessToken(process.raw(), TOKEN_QUERY, &raw mut token) }?;
    let token = own(token);
    win::sid_of_token(raw(&token), win::Which::User).map(Owner::Sid)
}
