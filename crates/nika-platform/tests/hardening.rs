//! The host hardening (S3) against real processes of the same user.
//!
//! The test binary starts itself again as helpers, told what to do by the env var
//! `HARDENING_ROLE`: H, a stand-in host that applies a policy and can start a child of its own, and
//! that child (the descendant prober), which tries on H what the policy must stop and answers with
//! a word, never with a byte it read. A test never hardens its own process: a policy is
//! process-wide and cannot be taken back.
//!
//! The Linux test checks the owner's pick L2: H stays dumpable and Yama stops the descendant. The
//! Linux and Windows tests run only on those systems (CI).

use nika_platform::channel::{ServerCheck, SiblingExeCheck, connect_checked};
#[cfg(not(windows))]
use nika_platform::hardening::HardeningError;
use nika_platform::hardening::{HardeningPolicy, harden_host};
use nika_platform::procinfo::{own_exe_realpath, start_time};
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;

use harness::Helper;

/// Entry point of the helper processes. A plain test run has no role and returns at once.
#[test]
fn hardening_child() {
    let Ok(role) = std::env::var(harness::ROLE_VAR) else {
        return;
    };
    harness::child_main(&role);
}

#[test]
fn pos_the_policy_that_does_nothing_is_applied() {
    assert_eq!(harden_host(HardeningPolicy::None), Ok(()));
}

#[cfg(not(windows))]
#[test]
fn neg_the_windows_dacl_off_windows_is_refused() {
    assert_eq!(
        harden_host(HardeningPolicy::WindowsDacl),
        Err(HardeningError::Unsupported)
    );
}

#[cfg(not(target_os = "linux"))]
#[test]
fn neg_there_is_no_yama_setting_off_linux() {
    assert_eq!(nika_platform::hardening::yama_ptrace_scope(), None);
}

/// A client (S10) reads the hardened host's user and program, so the hardening must not stop that.
#[test]
fn pos_hardened_host_still_passes_the_sibling_exe_check() {
    let temp = TempDir::new().unwrap();
    let endpoint = harness::endpoint_in(&temp);
    let mut host = Helper::holder(harness::os_policy(), &[]);
    host.listen(&endpoint);

    let me = current_owner().unwrap();
    let check = SiblingExeCheck::new(own_exe_realpath().unwrap());
    let conn = connect_checked(&endpoint, &me, &check).unwrap();
    drop(conn);

    let start = start_time(host.pid).unwrap();
    assert_eq!(check.is_live_host(host.pid, start), Ok(true));
}

/// L2: H stays dumpable. Yama (`ptrace_scope` of 1 or more) keeps a descendant out of its memory
/// and its descriptors. `environ` stays readable, so the host's environment must hold no secret:
/// the stand-in here is started with a cleared environment, as the host is with its keep-list.
#[cfg(target_os = "linux")]
#[test]
fn neg_s3_descendant_cannot_take_fds_or_memory() {
    use nika_platform::hardening::yama_ptrace_scope;

    let scope = yama_ptrace_scope();
    assert!(
        matches!(scope, Some(1..)),
        "S3 needs Yama ptrace_scope 1 or more, but it is {scope:?} (None: absent): a descendant \
         could attach to the host"
    );
    assert!(
        !probes::is_root(),
        "S3 is a claim about a normal user; this run is root (euid 0), which may attach to any \
         process"
    );

    let mut host = Helper::holder("none", &[]);
    assert_eq!(host.probe("mem"), "EACCES", "open /proc/H/mem");
    assert_eq!(host.probe("getfd"), "EPERM", "pidfd_getfd");
    assert_eq!(host.probe("environ"), "clean", "/proc/H/environ");

    // Controls: the probes reach H. Its parent (this process, an ancestor) may attach at scope 1,
    // and a NIKA_ name that H does hold is found.
    if scope == Some(1) {
        assert_eq!(probes::run("mem", host.pid, host.fd), "ok");
        assert_eq!(probes::run("getfd", host.pid, host.fd), "ok");
    }
    let mut planted = Helper::holder("none", &[("NIKA_PLANTED", "1")]);
    assert_eq!(planted.probe("environ"), "nika");
}

/// The rights the DACL denies, as the probe ids of the Windows prober.
#[cfg(windows)]
const DENIED_RIGHTS: [&str; 5] = [
    "vm-operation",
    "vm-read",
    "vm-write",
    "dup-handle",
    "create-thread",
];

#[cfg(windows)]
#[test]
fn neg_s3_child_cannot_open_the_host_for_dup_handle() {
    let mut host = Helper::holder("dacl", &[]);
    for right in DENIED_RIGHTS {
        assert_eq!(host.probe(right), "denied", "{right}");
    }
    // The right that S10 reads the host with is still granted.
    assert_eq!(host.probe("query-limited"), "ok");
}

/// The control of the test above: a host with no policy lets its child open all of it, so a
/// refusal above comes from the DACL.
#[cfg(windows)]
#[test]
fn pos_a_host_with_no_policy_lets_its_child_open_it() {
    let mut host = Helper::holder("none", &[]);
    for right in DENIED_RIGHTS {
        assert_eq!(host.probe(right), "ok", "{right}");
    }
}

#[cfg(windows)]
#[test]
fn pos_hardened_host_exe_is_still_readable() {
    let host = Helper::holder("dacl", &[]);
    let exe = nika_platform::procinfo::executable(host.pid);
    assert_eq!(exe, Ok(own_exe_realpath().unwrap()));
}

#[cfg(test)]
mod harness {
    use std::io::{self, BufRead, BufReader, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc::{self, Receiver};
    use std::thread;
    use std::time::Duration;

    use nika_platform::channel::{Endpoint, Listener};
    use nika_platform::hardening::{HardeningPolicy, harden_host};
    #[cfg(unix)]
    use nika_platform::private_fs::ensure_private_dir;
    use nika_platform::testing::TempDir;
    #[cfg(unix)]
    use nika_platform::user::current_owner;

    #[cfg(any(target_os = "linux", windows))]
    use crate::probes;

    /// The env var that turns a re-run of this binary into a helper. No `NIKA_` name, so it does
    /// not stand in H's environment as one.
    pub(crate) const ROLE_VAR: &str = "HARDENING_ROLE";
    /// Helpers start every answer line with this, so libtest's own output lines are skipped.
    const MARK: &str = "HARDENING ";
    /// The longest wait for one answer line from a helper.
    const WAIT: Duration = Duration::from_secs(30);

    /// The policy `compose` picks for this OS.
    pub(crate) fn os_policy() -> &'static str {
        if cfg!(windows) { "dacl" } else { "none" }
    }

    /// An endpoint in `temp` for a helper to listen at.
    pub(crate) fn endpoint_in(temp: &TempDir) -> Endpoint {
        #[cfg(unix)]
        {
            let run = temp.path().join("run");
            ensure_private_dir(&run, &current_owner().unwrap()).unwrap();
            Endpoint::Unix(run.join("h.sock"))
        }
        #[cfg(windows)]
        {
            let _ = temp;
            let suffix = u64::from_be_bytes(nika_platform::rand::random_bytes::<8>().unwrap());
            Endpoint::Pipe(format!(r"\\.\pipe\nika-test-hardening-{suffix:016x}"))
        }
    }

    /// A helper process this test started: killed and waited for when dropped, so no failure path
    /// leaves one behind.
    pub(crate) struct Helper {
        child: Child,
        stdin: Option<ChildStdin>,
        lines: Receiver<String>,
        /// Its process id.
        pub(crate) pid: u32,
        /// A descriptor it holds open (Unix), for `pidfd_getfd`.
        pub(crate) fd: i32,
    }

    impl Helper {
        /// Starts H with the policy `policy` (`none` or `dacl`) and waits until it is ready. On Unix
        /// its environment holds the role and `env` only.
        pub(crate) fn holder(policy: &str, env: &[(&str, &str)]) -> Self {
            let mut host = Self::spawn(&format!("holder:{policy}"), env);
            let ready = host.line();
            let fields: Vec<&str> = ready.split(' ').collect();
            let ["READY", pid, fd] = fields.as_slice() else {
                panic!("unreadable READY line: {ready}");
            };
            host.pid = pid.parse().unwrap();
            host.fd = fd.parse().unwrap();
            host
        }

        fn spawn(role: &str, env: &[(&str, &str)]) -> Self {
            let exe = std::env::current_exe().unwrap();
            let mut command = Command::new(exe);
            command.args(["--exact", "hardening_child", "--nocapture"]);
            // Windows keeps its environment: the system folder is found through it.
            if cfg!(unix) {
                command.env_clear();
            }
            let mut child = command
                .env(ROLE_VAR, role)
                .envs(env.iter().copied())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let stdout = child.stdout.take().unwrap();
            let (tx, lines) = mpsc::channel();
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    // Not only at the start: a serial libtest writes `test … ` before the
                    // test body's first line.
                    if let Some((_, answer)) = line.split_once(MARK)
                        && tx.send(answer.to_owned()).is_err()
                    {
                        break;
                    }
                }
            });
            let stdin = child.stdin.take();
            Self {
                child,
                stdin,
                lines,
                pid: 0,
                fd: 0,
            }
        }

        /// The next answer line; a closed pipe or a timeout is a failure, never an answer.
        fn line(&self) -> String {
            self.lines
                .recv_timeout(WAIT)
                .unwrap_or_else(|e| panic!("no line from a helper: {e}"))
        }

        /// Sends `command` to H and gives its `RESULT`.
        fn ask(&mut self, command: &str) -> String {
            let stdin = self.stdin.as_mut().unwrap();
            writeln!(stdin, "{command}").unwrap();
            stdin.flush().unwrap();
            let line = self.line();
            let Some(result) = line.strip_prefix("RESULT ") else {
                panic!("unreadable answer: {line}");
            };
            result.to_owned()
        }

        /// Makes H listen at `endpoint`.
        pub(crate) fn listen(&mut self, endpoint: &Endpoint) {
            let name = match endpoint {
                Endpoint::Unix(path) => path.to_str().unwrap().to_owned(),
                Endpoint::Pipe(name) => name.clone(),
            };
            assert_eq!(self.ask(&format!("listen {name}")), "ok");
        }

        /// What a child of H finds with the probe `id`.
        #[cfg(any(target_os = "linux", windows))]
        pub(crate) fn probe(&mut self, id: &str) -> String {
            self.ask(&format!("probe {id}"))
        }
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            self.stdin = None;
            // Best effort: the helper may have ended already.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// Runs the helper `role`: `holder:<policy>` or `prober:<probe id>:<pid of H>:<fd of H>`.
    pub(crate) fn child_main(role: &str) {
        let parts: Vec<&str> = role.split(':').collect();
        match parts.as_slice() {
            ["holder", policy] => holder_main(policy),
            #[cfg(any(target_os = "linux", windows))]
            ["prober", id, pid, fd] => say(&format!(
                "RESULT {}",
                probes::run(id, pid.parse().unwrap(), fd.parse().unwrap())
            )),
            _ => panic!("unknown role {role}"),
        }
    }

    /// H: applies the policy before it announces itself, holds a descriptor open and runs the
    /// commands the test sends, until its stdin closes.
    fn holder_main(policy: &str) {
        let policy = match policy {
            "none" => HardeningPolicy::None,
            "dacl" => HardeningPolicy::WindowsDacl,
            other => panic!("unknown policy {other}"),
        };
        harden_host(policy).unwrap();
        let (reader, _writer) = io::pipe().unwrap();
        #[cfg(unix)]
        let fd = std::os::fd::AsRawFd::as_raw_fd(&reader);
        #[cfg(windows)]
        let fd = {
            let _ = &reader;
            0
        };
        say(&format!("READY {} {fd}", std::process::id()));
        for line in io::stdin().lock().lines() {
            let line = line.unwrap();
            if let Some(name) = line.strip_prefix("listen ") {
                listen(name);
                say("RESULT ok");
            } else if let Some(id) = line.strip_prefix("probe ") {
                let role = format!("prober:{id}:{}:{fd}", std::process::id());
                let prober = Helper::spawn(&role, &[]);
                let answer = prober.line();
                say(&answer);
            } else {
                panic!("unknown command {line}");
            }
        }
    }

    /// Listens at `name` and keeps every connection until the process ends.
    fn listen(name: &str) {
        #[cfg(unix)]
        let endpoint = Endpoint::Unix(name.into());
        #[cfg(windows)]
        let endpoint = Endpoint::Pipe(name.to_owned());
        let listener = Listener::bind(&endpoint).unwrap();
        thread::spawn(move || {
            let mut kept = Vec::new();
            while let Ok(accepted) = listener.accept() {
                kept.push(accepted);
            }
        });
    }

    #[allow(
        clippy::print_stdout,
        reason = "a helper answers on stdout, which the process that started it reads"
    )]
    fn say(line: &str) {
        println!("{MARK}{line}");
    }
}

/// What the descendant tries on H. An answer is one word: `ok`, an errno or error name, or a
/// verdict about names.
#[cfg(test)]
#[cfg(target_os = "linux")]
mod probes {
    use std::fs::File;
    use std::io::{self, Read};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    /// The most bytes read from `/proc/<pid>/environ`.
    const ENVIRON_LIMIT: u64 = 64 * 1024;

    pub(crate) fn run(id: &str, pid: u32, fd: i32) -> String {
        let answer = match id {
            "mem" => File::open(format!("/proc/{pid}/mem")).map(drop),
            "getfd" => pidfd_getfd(pid, fd),
            "environ" => return environ(pid),
            other => panic!("unknown probe {other}"),
        };
        answer.map_or_else(|e| errno_name(&e), |()| "ok".to_owned())
    }

    /// `nika` when a name of H's environment starts with `NIKA_`, else `clean` when the role
    /// variable is there, which shows the read reached H, else `no-role`; or the errno.
    fn environ(pid: u32) -> String {
        let mut bytes = Vec::new();
        let read = File::open(format!("/proc/{pid}/environ"))
            .and_then(|file| file.take(ENVIRON_LIMIT).read_to_end(&mut bytes));
        if let Err(e) = read {
            return errno_name(&e);
        }
        let mut names = bytes
            .split(|&b| b == 0)
            .filter_map(|entry| entry.split(|&b| b == b'=').next());
        if names.clone().any(|name| name.starts_with(b"NIKA_")) {
            "nika"
        } else if names.any(|name| name == super::harness::ROLE_VAR.as_bytes()) {
            "clean"
        } else {
            "no-role"
        }
        .to_owned()
    }

    #[allow(
        unsafe_code,
        reason = "pidfd_open and pidfd_getfd have no libc wrapper, so the probe calls the raw syscalls"
    )]
    fn pidfd_getfd(pid: u32, fd: i32) -> io::Result<()> {
        let pid = libc::pid_t::try_from(pid).map_err(io::Error::other)?;
        // SAFETY: pidfd_open takes a pid and flags 0 as integers and no pointer; it returns a new
        // descriptor or -1.
        let raw = unsafe {
            libc::syscall(
                libc::SYS_pidfd_open,
                libc::c_long::from(pid),
                0 as libc::c_long,
            )
        };
        let pidfd = own(raw)?;
        // SAFETY: pidfd_getfd takes a pidfd, a target fd and flags 0 as integers and no pointer;
        // it returns a new descriptor in this process or -1.
        let raw = unsafe {
            libc::syscall(
                libc::SYS_pidfd_getfd,
                libc::c_long::from(pidfd.as_raw_fd()),
                libc::c_long::from(fd),
                0 as libc::c_long,
            )
        };
        // The copy of H's descriptor is closed at once and never read.
        own(raw).map(drop)
    }

    /// Wraps the descriptor a syscall returned, or gives its errno. Must run right after the
    /// syscall, before anything else can change errno.
    #[allow(
        unsafe_code,
        reason = "the descriptor a syscall just returned is wrapped so that it is closed on drop"
    )]
    fn own(ret: libc::c_long) -> io::Result<OwnedFd> {
        if ret < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = i32::try_from(ret).map_err(io::Error::other)?;
        // SAFETY: the kernel just returned `fd` as a new descriptor that nothing else owns.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    /// The errno name of `error`, or its number.
    fn errno_name(error: &io::Error) -> String {
        match error.raw_os_error() {
            Some(libc::EPERM) => "EPERM".to_owned(),
            Some(libc::EACCES) => "EACCES".to_owned(),
            Some(libc::ESRCH) => "ESRCH".to_owned(),
            Some(libc::ENOENT) => "ENOENT".to_owned(),
            Some(other) => format!("errno{other}"),
            None => "no-errno".to_owned(),
        }
    }

    /// Whether the test runs as root, which may attach to any process.
    #[allow(
        unsafe_code,
        reason = "geteuid has no arguments and cannot fail; std has no call for it"
    )]
    pub(crate) fn is_root() -> bool {
        // SAFETY: geteuid takes no arguments, touches no memory and always succeeds.
        unsafe { libc::geteuid() == 0 }
    }
}

/// What the descendant tries on H: open it with one right. `ok`, `denied` (access denied) or the
/// error code.
#[cfg(test)]
#[cfg(windows)]
mod probes {
    use ::windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE, LUID};
    use ::windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_DEBUG_NAME,
        SE_PRIVILEGE_REMOVED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
    };
    use ::windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_ACCESS_RIGHTS,
        PROCESS_CREATE_THREAD, PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
    };
    use ::windows::core::{Owned, PCWSTR};

    pub(crate) fn run(id: &str, pid: u32, _fd: i32) -> String {
        drop_debug_privilege();
        let right: PROCESS_ACCESS_RIGHTS = match id {
            "vm-operation" => PROCESS_VM_OPERATION,
            "vm-read" => PROCESS_VM_READ,
            "vm-write" => PROCESS_VM_WRITE,
            "dup-handle" => PROCESS_DUP_HANDLE,
            "create-thread" => PROCESS_CREATE_THREAD,
            "query-limited" => PROCESS_QUERY_LIMITED_INFORMATION,
            other => panic!("unknown probe {other}"),
        };
        open(right, pid)
    }

    /// Takes the debug privilege out of this process's token. A token with it enabled opens any
    /// process, whatever the DACL says, and the elevated shell of a CI runner may hand it down.
    #[allow(
        unsafe_code,
        reason = "the privilege is removed from the process token through Win32 calls"
    )]
    fn drop_debug_privilege() {
        let mut luid = LUID::default();
        // SAFETY: a null system name, a constant privilege name and a live out pointer.
        unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_DEBUG_NAME, &raw mut luid) }.unwrap();
        let mut token = HANDLE::default();
        // SAFETY: the pseudo handle needs no closing and `token` is a live out pointer.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &raw mut token) }
            .unwrap();
        // SAFETY: the handle is new and owned only here; `Owned` closes it.
        let token = unsafe { Owned::new(token) };
        let removed = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_REMOVED,
            }],
        };
        // SAFETY: `token` is open for adjusting, `removed` outlives the call and no previous
        // state is asked for. The call succeeds also for a token without the privilege.
        unsafe { AdjustTokenPrivileges(*token, false, Some(&raw const removed), 0, None, None) }
            .unwrap();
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
}
