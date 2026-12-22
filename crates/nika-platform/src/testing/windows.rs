//! Windows only: what the hardening tests (S3) ask of the host's DACL, as the helper processes of
//! the tests. It lives here because `unsafe` may be used in this crate only, and the tests of
//! `nika-platform` and of `nika-cli` both need it.
//!
//! - [`probe_process`] and [`probe_thread`] open a process or a thread with one right and say what
//!   came of it, in one word.
//! - [`EarlyHost`] is a host that was started suspended through the start path, so that a test can
//!   ask what a program could open before the host's own first instruction.
//! - [`ParentChild`] starts a child that names another process as its parent.
//! - [`measure_token_default_dacl`] applies the token default DACL upgrade to its own process and
//!   says what still works. The upgrade is built for this and for nothing else.
//! - [`trace_second_pass`] hardens its own process, then says what each step of a second
//!   `harden_host` finds, step by step and thread by thread.
//! - [`harden_beside_foreign_thread`] hardens its own process while one of its threads has a DACL
//!   that `harden_host` did not set, and says what `harden_host` answered.
//! - [`make_junction`] makes a junction for the tests of the safe reads.
//! - [`grant_to_everyone`] gives Everyone a right on one object, for the tests of the trusted
//!   chain.

mod files;

pub use self::files::{grant_to_everyone, make_junction};

use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::iter;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;

use ::windows::Win32::Foundation::{
    DBG_CONTINUE, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, GENERIC_READ, GENERIC_WRITE,
    HANDLE, LUID,
};
use ::windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_DEBUG_NAME,
    SE_PRIVILEGE_REMOVED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use ::windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};
use ::windows::Win32::System::Diagnostics::Debug::{
    ContinueDebugEvent, DEBUG_EVENT, DebugActiveProcess, DebugActiveProcessStop,
    DebugSetProcessKillOnExit, EXIT_PROCESS_DEBUG_EVENT, WaitForDebugEvent,
};
use ::windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT};
use ::windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetCurrentProcess, GetCurrentThreadId, GetProcessId, GetThreadId,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess, OpenProcessToken,
    OpenThread, PROC_THREAD_ATTRIBUTE_PARENT_PROCESS, PROCESS_ACCESS_RIGHTS, PROCESS_ALL_ACCESS,
    PROCESS_CREATE_PROCESS, PROCESS_CREATE_THREAD, PROCESS_DUP_HANDLE, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SUSPEND_RESUME, PROCESS_SYNCHRONIZE,
    PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE, STARTUPINFOEXW, STARTUPINFOW,
    THREAD_ACCESS_RIGHTS, THREAD_GET_CONTEXT, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_CONTEXT,
    THREAD_SUSPEND_RESUME, TerminateProcess, UpdateProcThreadAttribute,
};
use ::windows::core::{Owned, PCWSTR, PWSTR};

use crate::hardening::windows::{
    Object, dacl_words, holds_now, own_thread_ids, restrict_new_threads, rewrite_thread,
    set_foreign_thread_dacl, want_words, write_process,
};
use crate::hardening::{HardeningError, HardeningPolicy, harden_host};
use crate::process::windows::{Started, start_suspended};

/// How many debug events [`attach`] continues at most before it lets go. An attach queues a few
/// dozen (the process, its threads, its modules, a break-in).
const DEBUG_EVENT_LIMIT: u32 = 512;

/// How long [`attach`] waits for the next debug event, in milliseconds.
const DEBUG_EVENT_WAIT: u32 = 500;

/// What a probe asks of a process.
enum Probe {
    /// To open it with this right.
    Open(PROCESS_ACCESS_RIGHTS),
    /// To attach a debugger to it, and to let go again at once.
    DebugAttach,
}

/// Opens process `pid` with the right that `id` names and says what came of it, with a word and
/// never a byte of the process: `ok`, `denied` (access denied), `error0x…` (the code of another
/// error), `privilege-error0x…` (the debug privilege could not be removed, so nothing was asked),
/// `stuck0x…` (a debugger attached and could not let go) or `unknown-probe`.
///
/// The ids are `vm-operation`, `vm-read`, `vm-write`, `dup-handle`, `create-thread`,
/// `create-process`, `suspend-resume`, `write-dac`, `write-owner`, `read-control`, `synchronize`,
/// `query-limited`, `all-access` (`PROCESS_ALL_ACCESS`) and `debug-attach` (`DebugActiveProcess`,
/// then `DebugActiveProcessStop`; `ok` only when the debugger could let go again).
///
/// This removes the debug privilege from the token of the calling process, for good. Call it only
/// in a helper process that no other test shares.
#[must_use]
pub fn probe_process(id: &str, pid: u32) -> String {
    let Some(probe) = probe_of(id) else {
        return "unknown-probe".to_owned();
    };
    if let Err(word) = ready() {
        return word;
    }
    match probe {
        Probe::Open(right) => open(right, pid),
        Probe::DebugAttach => attach(pid),
    }
}

/// Opens thread `tid` with the right that `id` names and says what came of it, as
/// [`probe_process`] does, with `gone` for a thread that no longer exists.
///
/// The ids are `thread-set-context`, `thread-suspend-resume`, `thread-get-context`,
/// `thread-write-dac` and `thread-query-limited`.
///
/// This removes the debug privilege from the token of the calling process, for good. Call it only
/// in a helper process that no other test shares.
#[must_use]
pub fn probe_thread(id: &str, tid: u32) -> String {
    let Some(right) = thread_right_of(id) else {
        return "unknown-probe".to_owned();
    };
    match ready() {
        Ok(()) => open_thread(right, tid),
        Err(word) => word,
    }
}

/// The ids of the threads of this process that exist now.
///
/// # Errors
///
/// The error of the snapshot of the system's threads.
pub fn thread_ids() -> io::Result<Vec<u32>> {
    own_thread_ids()
}

/// The id of the calling thread.
#[must_use]
#[allow(
    unsafe_code,
    reason = "GetCurrentThreadId takes no argument and returns a number"
)]
pub fn current_thread_id() -> u32 {
    // SAFETY: the call has no argument that can be wrong.
    unsafe { GetCurrentThreadId() }
}

/// The right a probe id names.
fn probe_of(id: &str) -> Option<Probe> {
    Some(match id {
        "vm-operation" => Probe::Open(PROCESS_VM_OPERATION),
        "vm-read" => Probe::Open(PROCESS_VM_READ),
        "vm-write" => Probe::Open(PROCESS_VM_WRITE),
        "dup-handle" => Probe::Open(PROCESS_DUP_HANDLE),
        "create-thread" => Probe::Open(PROCESS_CREATE_THREAD),
        "create-process" => Probe::Open(PROCESS_CREATE_PROCESS),
        "suspend-resume" => Probe::Open(PROCESS_SUSPEND_RESUME),
        "write-dac" => Probe::Open(PROCESS_ACCESS_RIGHTS(WRITE_DAC.0)),
        "write-owner" => Probe::Open(PROCESS_ACCESS_RIGHTS(WRITE_OWNER.0)),
        "read-control" => Probe::Open(PROCESS_ACCESS_RIGHTS(READ_CONTROL.0)),
        "synchronize" => Probe::Open(PROCESS_SYNCHRONIZE),
        "query-limited" => Probe::Open(PROCESS_QUERY_LIMITED_INFORMATION),
        "all-access" => Probe::Open(PROCESS_ALL_ACCESS),
        "debug-attach" => Probe::DebugAttach,
        _ => return None,
    })
}

/// The right a thread probe id names.
fn thread_right_of(id: &str) -> Option<THREAD_ACCESS_RIGHTS> {
    Some(match id {
        "thread-set-context" => THREAD_SET_CONTEXT,
        "thread-suspend-resume" => THREAD_SUSPEND_RESUME,
        "thread-get-context" => THREAD_GET_CONTEXT,
        "thread-write-dac" => THREAD_ACCESS_RIGHTS(WRITE_DAC.0),
        "thread-query-limited" => THREAD_QUERY_LIMITED_INFORMATION,
        _ => return None,
    })
}

/// Takes the debug privilege out of this process, once: a helper that probes two pids asks the
/// token only the first time. The word is the answer of the probe when that failed.
fn ready() -> Result<(), String> {
    static DROPPED: OnceLock<Result<(), i32>> = OnceLock::new();
    match DROPPED.get_or_init(|| drop_debug_privilege().map_err(|e| e.code().0)) {
        Ok(()) => Ok(()),
        Err(code) => Err(format!("privilege-error{code:#010x}")),
    }
}

/// Takes the debug privilege out of this process's token. A token with it enabled opens any
/// process, whatever the DACL says, and the elevated shell of a CI runner may hand it down.
#[allow(
    unsafe_code,
    reason = "the privilege is removed from the process token through Win32 calls"
)]
fn drop_debug_privilege() -> ::windows::core::Result<()> {
    let mut luid = LUID::default();
    // SAFETY: a null system name, a constant privilege name and a live out pointer.
    unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_DEBUG_NAME, &raw mut luid) }?;
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle needs no closing and `token` is a live out pointer.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &raw mut token) }?;
    // SAFETY: the handle is new and owned only here; `Owned` closes it.
    let token = unsafe { Owned::new(token) };
    let removed = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_REMOVED,
        }],
    };
    // SAFETY: `token` is open for adjusting, `removed` outlives the call and no previous state is
    // asked for. The call succeeds also for a token without the privilege.
    unsafe { AdjustTokenPrivileges(*token, false, Some(&raw const removed), 0, None, None) }
}

#[allow(
    unsafe_code,
    reason = "OpenProcess takes plain values and returns a handle that is closed at once"
)]
fn open(right: PROCESS_ACCESS_RIGHTS, pid: u32) -> String {
    // SAFETY: `OpenProcess` takes plain values and returns a new handle or an error.
    match unsafe { OpenProcess(right, false, pid) } {
        Ok(handle) => {
            // SAFETY: the handle is new and owned only here; `Owned` closes it.
            drop(unsafe { Owned::new(handle) });
            "ok".to_owned()
        }
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => "denied".to_owned(),
        Err(e) => format!("error{:#010x}", e.code().0),
    }
}

#[allow(
    unsafe_code,
    reason = "OpenThread takes plain values and returns a handle that is closed at once"
)]
fn open_thread(right: THREAD_ACCESS_RIGHTS, tid: u32) -> String {
    // SAFETY: `OpenThread` takes plain values and returns a new handle or an error.
    match unsafe { OpenThread(right, false, tid) } {
        Ok(handle) => {
            // SAFETY: the handle is new and owned only here; `Owned` closes it.
            drop(unsafe { Owned::new(handle) });
            "ok".to_owned()
        }
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => "denied".to_owned(),
        // `OpenThread` gives this for an id that names no thread.
        Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => "gone".to_owned(),
        Err(e) => format!("error{:#010x}", e.code().0),
    }
}

/// Attaches a debugger to process `pid` and lets go at once. The process must live on: a debuggee
/// is killed when its debugger ends unless that is turned off, and an attach queues debug events
/// (the process, its threads and modules, a break-in) that stop it until each is continued, so
/// they are, until none comes for half a second, before the debugger detaches.
#[allow(
    unsafe_code,
    reason = "the debug calls of the OS take plain values and one live out pointer"
)]
fn attach(pid: u32) -> String {
    // SAFETY: the call takes a plain value.
    match unsafe { DebugActiveProcess(pid) } {
        Ok(()) => {}
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => return "denied".to_owned(),
        Err(e) => return format!("error{:#010x}", e.code().0),
    }
    // Only a thread that debugs a process can set this, so it comes after the attach: should the
    // detach below fail, the debuggee is not killed with this prober.
    // SAFETY: the call takes a plain value. A failure leaves the default, which only matters when
    // the detach fails.
    let _ = unsafe { DebugSetProcessKillOnExit(false) };
    let mut event = DEBUG_EVENT::default();
    for _ in 0..DEBUG_EVENT_LIMIT {
        // SAFETY: `event` is a live out pointer.
        if unsafe { WaitForDebugEvent(&raw mut event, DEBUG_EVENT_WAIT) }.is_err() {
            break;
        }
        // SAFETY: the ids come from the event the OS just gave.
        let _ = unsafe { ContinueDebugEvent(event.dwProcessId, event.dwThreadId, DBG_CONTINUE) };
        if event.dwDebugEventCode == EXIT_PROCESS_DEBUG_EVENT {
            break;
        }
    }
    // SAFETY: the call takes a plain value.
    match unsafe { DebugActiveProcessStop(pid) } {
        Ok(()) => "ok".to_owned(),
        Err(e) => format!("stuck{:#010x}", e.code().0),
    }
}

/// A stand-in for the host that was started suspended through the start path of `spawn_detached`,
/// with the DACL of the host or with none, and that is never resumed: not one instruction of it has
/// run, so what a test can open is what a program could open before the host's own first line. The
/// program is `ping`, which does no harm if something did resume it. Dropping it ends the process.
pub struct EarlyHost {
    started: Started,
    pid: u32,
    thread_id: u32,
}

impl EarlyHost {
    /// Starts a host suspended, with the DACL of the host when `with_descriptor` is set and with the
    /// default DACL of the token when not.
    ///
    /// # Errors
    ///
    /// The error of `CreateProcessW` or of making the descriptor.
    #[allow(
        unsafe_code,
        reason = "the ids of the new process and thread are read from their handles"
    )]
    pub fn start(with_descriptor: bool) -> io::Result<Self> {
        let (program, line) = ping_command()?;
        let started = start_suspended(&program, &line, with_descriptor)?;
        // SAFETY: both handles are open and owned by `started`, which outlives the calls.
        let (pid, thread_id) = unsafe {
            (
                GetProcessId(HANDLE(started.process.as_raw_handle())),
                GetThreadId(HANDLE(started.thread.as_raw_handle())),
            )
        };
        let host = Self {
            started,
            pid,
            thread_id,
        };
        if pid == 0 || thread_id == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(host)
    }

    /// The process id.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The id of its first thread.
    #[must_use]
    pub fn thread_id(&self) -> u32 {
        self.thread_id
    }

    /// What the DACLs of this host say next to the DACL `harden_host` would set, as `key=word`
    /// fields of one line with no spaces inside a value (the words are those of
    /// [`trace_second_pass`]): `process-held`, `thread-held`, `process-dacl` and `thread-dacl`.
    /// A host started with the descriptor of the start path should read `yes` twice: that is what
    /// the first `harden_host` of a real host meets, and it is then not written again. It measures
    /// and never fails.
    #[must_use]
    pub fn dacl_trace(&self) -> String {
        let process = Object::Process(self.pid);
        let thread = Object::Thread(self.thread_id);
        [
            format!("process-held={}", held_word(&holds_now(process))),
            format!("thread-held={}", held_word(&holds_now(thread))),
            format!("process-dacl={}", dacl_words(process)),
            format!("thread-dacl={}", dacl_words(thread)),
        ]
        .join(" ")
    }
}

impl Drop for EarlyHost {
    #[allow(
        unsafe_code,
        reason = "the process that this made is ended through its own handle"
    )]
    fn drop(&mut self) {
        // SAFETY: the handle is open and owned by `self.started`. A process that has ended already
        // gives an error, which says nothing more.
        let _ = unsafe { TerminateProcess(HANDLE(self.started.process.as_raw_handle()), 1) };
    }
}

/// A child process that was started with `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` naming another
/// process as its parent. It runs `ping` for half a minute, and dropping it ends it.
pub struct ParentChild {
    process: OwnedHandle,
    // Closed with the struct; the child's first thread.
    _thread: OwnedHandle,
    pid: u32,
}

impl ParentChild {
    /// Starts the child with process `parent_pid` as its parent. The caller needs
    /// `PROCESS_CREATE_PROCESS` on that process.
    ///
    /// # Errors
    ///
    /// The error of opening the parent, of making the attribute list or of `CreateProcessW`.
    #[allow(
        unsafe_code,
        reason = "the attribute list and the call that uses it are built with Win32 calls"
    )]
    pub fn start(parent_pid: u32) -> io::Result<Self> {
        // SAFETY: the call takes plain values and gives a new handle or an error.
        let parent = unsafe { OpenProcess(PROCESS_CREATE_PROCESS, false, parent_pid) }?;
        // SAFETY: the handle is new and owned only here; `Owned` closes it.
        let parent = unsafe { Owned::new(parent) };
        let (program, mut line) = ping_command()?;

        let mut size = 0_usize;
        // SAFETY: with no list the call only reports the size it needs, into `size`, a live out
        // pointer; it fails for that, so its result says nothing.
        let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &raw mut size) };
        // Aligned for a pointer, as the list needs.
        let mut buffer = vec![0_usize; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast::<c_void>());
        // SAFETY: `buffer` holds `size` bytes and outlives the list.
        unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &raw mut size) }?;
        let created = Self::create(list, *parent, &program, &mut line);
        // SAFETY: the list was initialised above and is deleted once.
        unsafe { DeleteProcThreadAttributeList(list) };
        created
    }

    /// The `CreateProcessW` call of the child, with the attribute list `list` filled in with
    /// `parent`.
    #[allow(
        unsafe_code,
        reason = "UpdateProcThreadAttribute and CreateProcessW take raw pointers"
    )]
    fn create(
        list: LPPROC_THREAD_ATTRIBUTE_LIST,
        parent: HANDLE,
        program: &[u16],
        line: &mut [u16],
    ) -> io::Result<Self> {
        let attribute = usize::try_from(PROC_THREAD_ATTRIBUTE_PARENT_PROCESS)
            .map_err(|_| io::Error::other("attribute too large"))?;
        // SAFETY: the list is initialised, `parent` lives until the end of this function, which is
        // past the `CreateProcessW` call below that reads the list, and the size is that of the
        // value.
        unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                attribute,
                Some(ptr::from_ref(&parent).cast::<c_void>()),
                size_of::<HANDLE>(),
                None,
                None,
            )
        }?;
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: u32::try_from(size_of::<STARTUPINFOEXW>())
                    .map_err(|_| io::Error::other("startup information too large"))?,
                ..STARTUPINFOW::default()
            },
            lpAttributeList: list,
        };
        let mut process = PROCESS_INFORMATION::default();
        // SAFETY: `program` and `line` are NUL-terminated UTF-16 and `line` is writable;
        // `startup` has its size set and its list is live; `process` is a live out pointer. No
        // handle is inherited and the environment is the caller's.
        unsafe {
            CreateProcessW(
                PCWSTR(program.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
                None,
                PCWSTR::null(),
                (&raw const startup).cast(),
                &raw mut process,
            )
        }?;
        Ok(Self {
            // SAFETY: the call succeeded, so these are new, open handles that nothing else owns.
            process: unsafe { OwnedHandle::from_raw_handle(process.hProcess.0) },
            // SAFETY: as for the process handle above.
            _thread: unsafe { OwnedHandle::from_raw_handle(process.hThread.0) },
            pid: process.dwProcessId,
        })
    }

    /// The process id of the child.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid
    }
}

impl Drop for ParentChild {
    #[allow(
        unsafe_code,
        reason = "the process that this made is ended through its own handle"
    )]
    fn drop(&mut self) {
        // SAFETY: the handle is open and owned by `self`. A process that has ended already gives
        // an error, which says nothing more.
        let _ = unsafe { TerminateProcess(HANDLE(self.process.as_raw_handle()), 1) };
    }
}

/// The path of a system program, `<SystemRoot>\System32\<name>`, with the fixed name.
fn system_program(name: &str) -> io::Result<PathBuf> {
    let root =
        std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("SystemRoot is not set"))?;
    Ok(PathBuf::from(root).join("System32").join(name))
}

/// The program and the command line of the child of [`ParentChild`], both NUL-terminated UTF-16:
/// `ping -n 30 127.0.0.1`, a program that lives about half a minute and needs nothing.
fn ping_command() -> io::Result<(Vec<u16>, Vec<u16>)> {
    let exe = system_program("ping.exe")?;
    let wide: Vec<u16> = exe.as_os_str().encode_wide().collect();
    let program: Vec<u16> = wide.iter().copied().chain(iter::once(0)).collect();
    let line: Vec<u16> = iter::once(u16::from(b'"'))
        .chain(wide)
        .chain("\" -n 30 127.0.0.1".encode_utf16())
        .chain(iter::once(0))
        .collect();
    Ok((program, line))
}

/// Applies the token default DACL upgrade to this process, in the narrow form or the `full` one,
/// and says what still works afterwards, as one line of `key=word` fields: `anon-pipe`,
/// `named-pipe` and `spawn` (`ok` or `denied` or `error0x…`: whether this process can still make
/// an anonymous pipe, make a named pipe and open it as its own client, and start a child with
/// piped output), and `set-context`, `suspend-resume` and `write-dac` (what a thread made after
/// the change answers when it is opened with that right).
///
/// A word with no `=` is the whole answer when the upgrade itself could not be applied.
///
/// This **changes the token of the calling process**, for good, and so everything it makes after.
/// Call it only in a helper process that no other test shares.
#[must_use]
pub fn measure_token_default_dacl(full: bool) -> String {
    if let Err(e) = restrict_new_threads(full) {
        return format!("apply-error{:#010x}", e.raw_os_error().unwrap_or(0));
    }
    let mut fields = vec![
        format!("anon-pipe={}", word_of(anonymous_pipe())),
        format!("named-pipe={}", word_of(named_pipe())),
        format!("spawn={}", word_of(spawn_with_pipe())),
    ];
    fields.extend(new_thread_fields());
    fields.join(" ")
}

/// Hardens this process with `harden_host`, then says what each step of a second call finds, as
/// one line of `key=word` fields with no spaces inside a value:
///
/// - `harden-before` and `harden-after`: the answer of a `harden_host` at the start of the trace
///   and one at its end: `ok`, `denied` or `error0x…`. In a helper that started with a failed
///   policy (`holder-failed`) the first is a later call than the one that failed;
/// - `threads`: how many threads this process has after the first call;
/// - `process-want` and `thread-want`: the DACL `harden_host` sets, for a process and for a
///   thread, one entry each, joined by semicolons: `D` (deny) or `A` (allow), the rights in
///   hexadecimal, for whom (`user`, `system`, `owner-rights` or `other`, never a SID) and the
///   entry's flags as `flags0x..`. A DACL the kernel gives back with a flag other than
///   `flags0x00` is another DACL than the one `harden_host` sets;
/// - `process-dacl`: the DACL the process has, in the same words;
/// - `process-held`: `yes` when the process has the DACL `harden_host` sets, `no`, or
///   `unreadable0x…`;
/// - `process-write`: the answer of the write of that DACL through the pseudo handle;
/// - `t<id>` for each thread (`t<id>*` for the calling one): `held` as for the process, `wd`,
///   `rc` and `ctx`, the answers of opening it for `WRITE_DAC | READ_CONTROL`, for `READ_CONTROL`
///   and for `THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME`, `write`, the answer of the write of
///   its DACL, and, when `held` is not `yes`, `dacl`, the DACL the thread has.
///
/// It measures and never fails. Call it only in a helper process that no other test shares, on a
/// thread that is not the first one, as the host's tests do.
#[must_use]
pub fn trace_second_pass() -> String {
    let mut fields = vec![format!("harden-before={}", hardening_word(one_pass()))];
    let me = current_thread_id();
    let pid = std::process::id();
    let ids = own_thread_ids().unwrap_or_else(|e| {
        fields.push(format!(
            "threads-error{:#010x}",
            e.raw_os_error().unwrap_or(0)
        ));
        Vec::new()
    });
    fields.push(format!("threads={}", ids.len()));
    fields.push(format!("process-want={}", want_words(Object::Process(pid))));
    fields.push(format!("thread-want={}", want_words(Object::Thread(me))));
    fields.push(format!("process-dacl={}", dacl_words(Object::Process(pid))));
    fields.push(format!(
        "process-held={}",
        held_word(&holds_now(Object::Process(pid)))
    ));
    fields.push(format!("process-write={}", word_of(write_process())));
    fields.extend(ids.into_iter().map(|id| thread_field(id, me)));
    fields.push(format!("harden-after={}", hardening_word(one_pass())));
    fields.join(" ")
}

/// Hardens this process with `harden_host` while one of its threads has a DACL that is not the one
/// `harden_host` sets, and answers with one word: what `harden_host` said (`ok`, `denied`,
/// `error0x…` or `unsupported`).
///
/// The thread is made here and sets its own DACL. With `refuse_rewrite` that DACL refuses
/// `WRITE_DAC` and `THREAD_SET_CONTEXT` and grants `THREAD_SUSPEND_RESUME`, so nothing about the
/// thread shows that this process hardened it, and `harden_host` must not pass it; without it the
/// DACL can be rewritten, and `harden_host` does. A word that is none of those says the setup did
/// not hold: `privilege-error0x…`, `spawn-error0x…`, `no-thread`, `setup-error0x…`,
/// `setup-held-…` (the thread has the DACL `harden_host` sets, or it could not be read),
/// `not-refusing` (the thread opens for `WRITE_DAC` when it must not), `not-rewritten`
/// (`harden_host` said `ok` and the thread still has another DACL) and `second-pass-…` (for the
/// thread that can be rewritten: a second `harden_host` in this process, which has no debug
/// privilege, did not say `ok`, so a thread that was hardened was not found to be).
///
/// This **hardens the calling process** for good and removes its debug privilege. Call it only in
/// a helper process that no other test shares.
#[must_use]
pub fn harden_beside_foreign_thread(refuse_rewrite: bool) -> String {
    // A token with the debug privilege opens any thread whatever its DACL says, which would make
    // the thread below writable.
    if let Err(word) = ready() {
        return word;
    }
    let (made_tx, made_rx) = mpsc::channel();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let spawned = thread::Builder::new().spawn(move || {
        let made =
            set_foreign_thread_dacl(refuse_rewrite).map_err(|e| e.raw_os_error().unwrap_or(0));
        let _ = made_tx.send((current_thread_id(), made));
        // Held until the sender is dropped.
        let _ = stop_rx.recv();
    });
    let thread = match spawned {
        Ok(thread) => thread,
        Err(e) => return format!("spawn-error{:#010x}", e.raw_os_error().unwrap_or(0)),
    };
    let word = match made_rx.recv() {
        Ok((id, Ok(()))) => harden_with_thread(id, refuse_rewrite),
        Ok((_, Err(code))) => format!("setup-error{code:#010x}"),
        Err(_) => "no-thread".to_owned(),
    };
    drop(stop_tx);
    let _ = thread.join();
    word
}

/// The second half of [`harden_beside_foreign_thread`], once thread `id` has its own DACL.
fn harden_with_thread(id: u32, refuse_rewrite: bool) -> String {
    let object = Object::Thread(id);
    let held = holds_now(object);
    if !matches!(held, Ok(false)) {
        return format!("setup-held-{}", held_word(&held));
    }
    let set_dac = THREAD_ACCESS_RIGHTS(WRITE_DAC.0 | READ_CONTROL.0);
    if refuse_rewrite && open_thread(set_dac, id) != "denied" {
        return "not-refusing".to_owned();
    }
    let word = hardening_word(one_pass());
    if !refuse_rewrite && word == "ok" {
        if !matches!(holds_now(object), Ok(true)) {
            return "not-rewritten".to_owned();
        }
        // Every thread is hardened now, and this process has no debug privilege (`ready()`), so a
        // second call reads each DACL as an unprivileged host does and must find all of them.
        let second = hardening_word(one_pass());
        if second != "ok" {
            return format!("second-pass-{second}");
        }
    }
    word
}

/// The field of [`trace_second_pass`] for thread `id`, `me` being the calling thread. What the
/// thread has and what it answers to an open come before the write, which may change it.
fn thread_field(id: u32, me: u32) -> String {
    let object = Object::Thread(id);
    let held = holds_now(object);
    let has = if matches!(held, Ok(true)) {
        String::new()
    } else {
        format!(",dacl:{}", dacl_words(object))
    };
    let set_dac = THREAD_ACCESS_RIGHTS(WRITE_DAC.0 | READ_CONTROL.0);
    let read = THREAD_ACCESS_RIGHTS(READ_CONTROL.0);
    let context = THREAD_ACCESS_RIGHTS(THREAD_SET_CONTEXT.0 | THREAD_SUSPEND_RESUME.0);
    let opens = format!(
        "wd:{},rc:{},ctx:{}",
        open_thread(set_dac, id),
        open_thread(read, id),
        open_thread(context, id)
    );
    let mark = if id == me { "*" } else { "" };
    format!(
        "t{id}{mark}=held:{},{opens},write:{}{has}",
        held_word(&held),
        word_of(rewrite_thread(id))
    )
}

/// One call of `harden_host` with the policy of Windows.
fn one_pass() -> Result<(), HardeningError> {
    harden_host(HardeningPolicy::WindowsDacl)
}

/// A word for the answer of `harden_host`: `ok`, `denied` or `error0x…`.
fn hardening_word(result: Result<(), HardeningError>) -> String {
    match result {
        Ok(()) => "ok".to_owned(),
        Err(HardeningError::Os {
            kind: io::ErrorKind::PermissionDenied,
            ..
        }) => "denied".to_owned(),
        Err(HardeningError::Os { code, .. }) => format!("error{:#010x}", code.unwrap_or(0)),
        Err(HardeningError::Unsupported) => "unsupported".to_owned(),
    }
}

/// A word for whether an object has the DACL: `yes`, `no` or `unreadable0x…`.
fn held_word(result: &io::Result<bool>) -> String {
    match result {
        Ok(true) => "yes".to_owned(),
        Ok(false) => "no".to_owned(),
        Err(e) => format!("unreadable{:#010x}", e.raw_os_error().unwrap_or(0)),
    }
}

/// A word for the result of a step: `ok`, `denied` or `error0x…`.
fn word_of(result: io::Result<()>) -> String {
    match result {
        Ok(()) => "ok".to_owned(),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => "denied".to_owned(),
        Err(e) => format!("error{:#010x}", e.raw_os_error().unwrap_or(0)),
    }
}

/// An anonymous pipe of std, written to and read from.
fn anonymous_pipe() -> io::Result<()> {
    let (mut reader, mut writer) = io::pipe()?;
    writer.write_all(b"x")?;
    let mut byte = [0_u8; 1];
    reader.read_exact(&mut byte)
}

/// A named pipe made with the default security, opened as its own client for reading and writing.
#[allow(
    unsafe_code,
    reason = "the pipe is made and opened with Win32 calls and both handles are closed after use"
)]
fn named_pipe() -> io::Result<()> {
    let name: Vec<u16> = format!(r"\\.\pipe\nika-token-default-{}", std::process::id())
        .encode_utf16()
        .chain(iter::once(0))
        .collect();
    // SAFETY: `name` is NUL-terminated UTF-16 that outlives the call; no security attributes are
    // passed, so the pipe gets the default DACL of the token.
    let server = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_WAIT,
            1,
            4096,
            4096,
            0,
            None,
        )
    };
    if server.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle is new and owned only here; `Owned` closes it.
    let _server = unsafe { Owned::new(server) };
    // SAFETY: `name` is NUL-terminated UTF-16 that outlives the call; every other pointer is null.
    let client = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }?;
    // SAFETY: the handle is new and owned only here; `Owned` closes it.
    drop(unsafe { Owned::new(client) });
    Ok(())
}

/// A child with its output piped, which is how an agent is started, and which makes std make a
/// named pipe and open both its ends.
fn spawn_with_pipe() -> io::Result<()> {
    let output = Command::new(system_program("cmd.exe")?)
        .args(["/D", "/C", "echo", "ok"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    if output.status.success() && output.stdout.starts_with(b"ok") {
        Ok(())
    } else {
        Err(io::Error::other("the child gave no answer"))
    }
}

/// What a thread made after the upgrade answers to the three rights the DACL denies, as `key=word`
/// fields. The thread is made here and is gone when this returns.
fn new_thread_fields() -> Vec<String> {
    let (id_tx, id_rx) = mpsc::channel();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let spawned = thread::Builder::new().spawn(move || {
        let _ = id_tx.send(current_thread_id());
        // Held until the sender is dropped.
        let _ = stop_rx.recv();
    });
    let thread = match spawned {
        Ok(thread) => thread,
        Err(e) => return vec![format!("thread={}", word_of(Err(e)))],
    };
    let fields = match id_rx.recv() {
        Ok(tid) => [
            ("set-context", "thread-set-context"),
            ("suspend-resume", "thread-suspend-resume"),
            ("write-dac", "thread-write-dac"),
        ]
        .iter()
        .map(|(key, id)| format!("{key}={}", probe_thread(id, tid)))
        .collect(),
        Err(_) => vec!["thread=no-id".to_owned()],
    };
    drop(stop_tx);
    let _ = thread.join();
    fields
}
