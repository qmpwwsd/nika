//! Spike for the local channel's server-identity check (E1.2 task 1, ruling R3): what a
//! non-dumpable process hides from other processes of the same user.
//!
//! The test binary starts itself again as helper processes, chosen by the env var
//! `NIKA_SPIKE_ROLE`: a holder H (dumpable or not, with an open pipe fd), a sibling prober (a
//! second child of the test) and a descendant prober (a child of H). A probe answers `ok` or an
//! errno name and never prints a byte it read. On Linux `spike_table_linux` prints the measured
//! table; on macOS the tests check that `proc_pidpath` reads the holder.

#[cfg(any(target_os = "linux", target_os = "macos"))]
use harness::{Answer, Dumpable, Holder, Probe, Role};

/// Entry point of the helper processes. A plain test run has no role and returns at once.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn spike_child() {
    let Ok(role) = std::env::var(harness::ROLE_VAR) else {
        return;
    };
    if let Err(why) = harness::child_main(&role) {
        panic!("spike helper `{role}` failed: {why}");
    }
}

/// Measures every probe from both prober roles against one H. Each row is printed the moment it
/// is known (`--nocapture` shows it live), so a later failure cannot take it back. A harness
/// error (H does not start, a probe times out, a pipe closes) becomes a row ending in
/// `harness error: <text>` and is counted; the loops go on.
#[cfg(target_os = "linux")]
#[allow(
    clippy::print_stdout,
    reason = "the spike's table rows are its output, printed live"
)]
fn measure(
    dumpable: Dumpable,
    harness_errors: &mut u32,
    controls: &mut Vec<(Role, Probe, Answer)>,
) {
    let mut holder = Holder::start(dumpable);
    for from in [Role::Sibling, Role::Descendant] {
        for &probe in Probe::ALL {
            let measured = match &mut holder {
                Ok(holder) => holder.probe(from, probe),
                Err(why) => Err(format!("holder start failed: {why}")),
            };
            // H's own read-back when it started, else what was asked for.
            let state = holder.as_ref().map_or(dumpable.state(), Holder::dumpable);
            match measured {
                Ok(answer) => {
                    println!("{}", harness::row(probe, from, state, answer.text()));
                    if dumpable == Dumpable::Yes && matches!(probe, Probe::Exe | Probe::Environ) {
                        controls.push((from, probe, answer));
                    }
                }
                Err(why) => {
                    *harness_errors += 1;
                    let result = format!("harness error: {why}");
                    println!("{}", harness::row(probe, from, state, &result));
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn spike_table_linux() {
    println!("== spike_dumpable: what a non-dumpable host hides (Linux) ==");
    println!("yama ptrace_scope: {}", yama_scope());
    println!("euid is 0: {}", if euid_is_root() { "yes" } else { "no" });
    println!("probe | from | H dumpable | ok or errno");
    let mut harness_errors = 0;
    let mut controls = Vec::new();
    for dumpable in [Dumpable::Yes, Dumpable::No] {
        measure(dumpable, &mut harness_errors, &mut controls);
    }
    assert_eq!(
        harness_errors, 0,
        "{harness_errors} rows are harness errors; the rows above show which"
    );
    // Positive control: reads of a dumpable same-user process are not limited by Yama, so every
    // one of these must be `ok`. If not, the harness measures nothing (wrong pid, no /proc).
    for (from, probe, answer) in controls {
        assert_eq!(
            answer,
            Answer::Ok,
            "control: {} from a {} of a dumpable H",
            probe.name(),
            from.name()
        );
    }
}

/// The S3 claim as the brief states it: `environ` and `pidfd_getfd` of a non-dumpable H are
/// blocked from a descendant. If this fails, stop: the S3 plan is wrong.
///
/// Only the `Environ` assertion shows the non-dumpable effect, because its positive control
/// below proves the same probe opens on a dumpable H. Under Yama >= 1, `pidfd_getfd` from a
/// descendant is refused for a dumpable H too (a descendant is not an ancestor of H), so that
/// assertion holds with or without `PR_SET_DUMPABLE`. The rows of `spike_table_linux` are the
/// evidence for the pick.
///
/// As root (`CAP_SYS_PTRACE`) the claim does not hold; it is about a normal user, so the test
/// prints a notice and returns.
#[cfg(target_os = "linux")]
#[test]
fn spike_non_dumpable_blocks_descendant_reads() {
    if euid_is_root() {
        println!(
            "spike_non_dumpable_blocks_descendant_reads: skipped, euid is 0 (root has \
             CAP_SYS_PTRACE; the claim is about a normal user)"
        );
        return;
    }
    let mut hidden = Holder::start(Dumpable::No).unwrap();
    for probe in [Probe::Environ, Probe::PidfdGetfd] {
        let answer = hidden.probe(Role::Descendant, probe).unwrap();
        // A permission errno, not ESRCH or ENOSYS: the probe must have reached the host.
        assert!(
            answer.is_permission_denied(),
            "{} should be blocked from a descendant of a non-dumpable H by a permission errno, \
             but answered {}",
            probe.name(),
            answer.text()
        );
    }
    // Positive control with the same probe code: environ of a dumpable H opens.
    let mut open = Holder::start(Dumpable::Yes).unwrap();
    assert_eq!(
        open.probe(Role::Descendant, Probe::Environ).unwrap(),
        Answer::Ok
    );
}

#[cfg(target_os = "macos")]
#[test]
fn spike_proc_pidpath_reads_a_sibling() {
    let mut holder = Holder::start(Dumpable::Yes).unwrap();
    let answer = holder.probe(Role::Sibling, Probe::Pidpath).unwrap();
    println!(
        "{}",
        harness::row(
            Probe::Pidpath,
            Role::Sibling,
            holder.dumpable(),
            answer.text()
        )
    );
    assert_eq!(answer, Answer::Ok);
}

#[cfg(target_os = "macos")]
#[test]
fn spike_proc_pidpath_reads_a_descendant() {
    let mut holder = Holder::start(Dumpable::Yes).unwrap();
    let answer = holder.probe(Role::Descendant, Probe::Pidpath).unwrap();
    println!(
        "{}",
        harness::row(
            Probe::Pidpath,
            Role::Descendant,
            holder.dumpable(),
            answer.text()
        )
    );
    assert_eq!(answer, Answer::Ok);
}

/// The kernel's Yama setting, or `absent`.
#[cfg(target_os = "linux")]
fn yama_scope() -> String {
    match std::fs::read_to_string("/proc/sys/kernel/yama/ptrace_scope") {
        Ok(text) => {
            let value = text.trim();
            if value.len() == 1 && value.bytes().all(|b| b.is_ascii_digit()) {
                value.to_owned()
            } else {
                "unreadable".to_owned()
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "absent".to_owned(),
        Err(e) => harness::errno_name(&e),
    }
}

/// Whether the test runs as root, which has `CAP_SYS_PTRACE` and would hide the effect.
#[cfg(target_os = "linux")]
#[allow(
    unsafe_code,
    reason = "geteuid has no arguments and cannot fail; the table says whether it was measured as root"
)]
fn euid_is_root() -> bool {
    // SAFETY: geteuid takes no arguments, touches no memory and always succeeds.
    unsafe { libc::geteuid() == 0 }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod harness {
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::fd::AsRawFd;
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    /// The env var that turns a re-run of this binary into a helper process.
    pub(crate) const ROLE_VAR: &str = "NIKA_SPIKE_ROLE";
    /// Helpers start every answer line with this, so libtest's own output lines are skipped.
    const MARK: &str = "NIKA_SPIKE ";
    /// The longest wait for one answer line from a helper.
    const WAIT: Duration = Duration::from_secs(30);

    /// The errno name of `error`: only this ever leaves a probe, never data it read.
    pub(crate) fn errno_name(error: &io::Error) -> String {
        let name = match error.raw_os_error() {
            Some(libc::EPERM) => "EPERM",
            Some(libc::ENOENT) => "ENOENT",
            Some(libc::ESRCH) => "ESRCH",
            Some(libc::EIO) => "EIO",
            Some(libc::EBADF) => "EBADF",
            Some(libc::ENOMEM) => "ENOMEM",
            Some(libc::EACCES) => "EACCES",
            Some(libc::EFAULT) => "EFAULT",
            Some(libc::EBUSY) => "EBUSY",
            Some(libc::EINVAL) => "EINVAL",
            Some(libc::ENFILE) => "ENFILE",
            Some(libc::EMFILE) => "EMFILE",
            Some(libc::ENOSYS) => "ENOSYS",
            Some(other) => return format!("errno{other}"),
            None => "no-errno",
        };
        name.to_owned()
    }

    /// Whether H has switched off its dumpable flag.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Dumpable {
        Yes,
        No,
    }

    impl Dumpable {
        /// The word in the role string.
        fn word(self) -> &'static str {
            match self {
                Self::Yes => "dumpable",
                Self::No => "nondumpable",
            }
        }

        fn parse(word: &str) -> Option<Self> {
            [Self::Yes, Self::No].into_iter().find(|d| d.word() == word)
        }

        /// What the holder reads back about itself once the setting took effect.
        pub(crate) fn state(self) -> &'static str {
            match self {
                Self::Yes => "yes",
                Self::No => "no",
            }
        }
    }

    /// Where a prober stands in relation to the holder H.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum Role {
        /// A second child of the test, next to H.
        Sibling,
        /// A child of H.
        Descendant,
    }

    impl Role {
        pub(crate) fn name(self) -> &'static str {
            match self {
                Self::Sibling => "sibling",
                Self::Descendant => "descendant",
            }
        }
    }

    /// One thing a prober tries on H.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Probe {
        /// `readlink /proc/H/exe`.
        #[cfg(target_os = "linux")]
        Exe,
        /// Open and read a few bytes of `/proc/H/environ`.
        #[cfg(target_os = "linux")]
        Environ,
        /// Open `/proc/H/mem`.
        #[cfg(target_os = "linux")]
        Mem,
        /// `pidfd_getfd(pidfd_open(H), fd)`.
        #[cfg(target_os = "linux")]
        PidfdGetfd,
        /// `proc_pidpath(H)`.
        #[cfg(target_os = "macos")]
        Pidpath,
    }

    impl Probe {
        pub(crate) const ALL: &[Self] = sys::ALL;

        /// The short word used in role strings and on the holder's stdin.
        fn id(self) -> &'static str {
            match self {
                #[cfg(target_os = "linux")]
                Self::Exe => "exe",
                #[cfg(target_os = "linux")]
                Self::Environ => "environ",
                #[cfg(target_os = "linux")]
                Self::Mem => "mem",
                #[cfg(target_os = "linux")]
                Self::PidfdGetfd => "pidfd_getfd",
                #[cfg(target_os = "macos")]
                Self::Pidpath => "pidpath",
            }
        }

        /// The name in the table.
        pub(crate) fn name(self) -> &'static str {
            match self {
                #[cfg(target_os = "linux")]
                Self::Exe => "readlink /proc/H/exe",
                #[cfg(target_os = "linux")]
                Self::Environ => "read /proc/H/environ",
                #[cfg(target_os = "linux")]
                Self::Mem => "open /proc/H/mem",
                #[cfg(target_os = "linux")]
                Self::PidfdGetfd => "pidfd_getfd(pidfd_open(H), fd)",
                #[cfg(target_os = "macos")]
                Self::Pidpath => "proc_pidpath(H)",
            }
        }

        fn parse(id: &str) -> Option<Self> {
            Self::ALL.iter().copied().find(|p| p.id() == id)
        }

        fn run(self, pid: u32, fd: i32) -> Answer {
            match sys::run(self, pid, fd) {
                Ok(()) => Answer::Ok,
                Err(name) => Answer::Errno(name),
            }
        }
    }

    /// What a probe measured: it worked, or the errno name it failed with.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum Answer {
        Ok,
        Errno(String),
    }

    impl Answer {
        fn parse(text: &str) -> Self {
            if text == "ok" {
                Self::Ok
            } else {
                Self::Errno(text.to_owned())
            }
        }

        pub(crate) fn text(&self) -> &str {
            match self {
                Self::Ok => "ok",
                Self::Errno(name) => name,
            }
        }

        /// Whether the kernel refused for lack of permission, as opposed to a probe that never
        /// reached H (`ESRCH`, `ENOENT`, `ENOSYS`).
        #[cfg(target_os = "linux")]
        pub(crate) fn is_permission_denied(&self) -> bool {
            matches!(self, Self::Errno(name) if name == "EACCES" || name == "EPERM")
        }
    }

    /// A helper process this test started: killed and waited for when dropped, so no failure
    /// path leaves one behind. Only answer lines (starting with `MARK`) are kept.
    struct Proc {
        child: Child,
        stdin: Option<ChildStdin>,
        lines: Receiver<String>,
    }

    impl Proc {
        /// Starts `exe` again as the helper `role`, with an env built from scratch (just the role).
        fn spawn(exe: &Path, role: &str, piped_stdin: bool) -> Result<Self, String> {
            let mut child = Command::new(exe)
                .args(["--exact", "spike_child", "--nocapture"])
                .env_clear()
                .env(ROLE_VAR, role)
                .stdin(if piped_stdin {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|e| format!("cannot start a helper: {}", errno_name(&e)))?;
            let Some(stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                return Err("a helper has no stdout pipe".to_owned());
            };
            let (tx, lines) = mpsc::channel();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    // Not only at the start: a serial libtest writes `test spike_child ... `
                    // before the test body's first line.
                    if let Some((_, answer)) = line.split_once(MARK)
                        && tx.send(answer.to_owned()).is_err()
                    {
                        break;
                    }
                }
            });
            let stdin = child.stdin.take();
            Ok(Self {
                child,
                stdin,
                lines,
            })
        }

        /// The rest of the next answer line, which must start with the word `kind`. A closed
        /// pipe or a timeout is an error, never an answer.
        fn expect(&self, kind: &str) -> Result<String, String> {
            let line = self
                .lines
                .recv_timeout(WAIT)
                .map_err(|e| format!("no {kind} line from a helper: {e}"))?;
            match line.split_once(' ') {
                Some((word, rest)) if word == kind => Ok(rest.to_owned()),
                _ => Err(format!("expected a {kind} line from a helper")),
            }
        }

        fn send(&mut self, line: &str) -> Result<(), String> {
            let stdin = self.stdin.as_mut().ok_or("a helper's stdin is closed")?;
            writeln!(stdin, "{line}")
                .and_then(|()| stdin.flush())
                .map_err(|e| format!("cannot write to a helper: {}", errno_name(&e)))
        }

        /// Waits for a helper that is about to end by itself.
        fn wait(&mut self) -> Result<(), String> {
            self.stdin = None;
            let status = self
                .child
                .wait()
                .map_err(|e| format!("cannot wait for a helper: {}", errno_name(&e)))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("a helper ended with {status}"))
            }
        }
    }

    impl Drop for Proc {
        fn drop(&mut self) {
            self.stdin = None;
            // Best effort: the helper may have ended already.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// The holder H: a child of the test that keeps a pipe open and answers for its descendants.
    pub(crate) struct Holder {
        proc: Proc,
        exe: PathBuf,
        pid: u32,
        fd: i32,
        /// The dumpable state H read back about itself (`yes`, `no`, or `n/a` off Linux).
        dumpable: String,
        /// Set when a descendant probe failed in the harness: H's answer line may still arrive
        /// later and would be taken for the answer to a later probe, so none is asked again.
        descendant_broken: bool,
    }

    impl Holder {
        /// Starts H and checks that its dumpable state is the one asked for.
        pub(crate) fn start(dumpable: Dumpable) -> Result<Self, String> {
            let exe = std::env::current_exe()
                .map_err(|e| format!("no path of the test binary: {}", errno_name(&e)))?;
            let proc = Proc::spawn(&exe, &format!("holder:{}", dumpable.word()), true)?;
            let ready = proc.expect("READY")?;
            let fields: Vec<&str> = ready.split(' ').collect();
            let [pid, fd, state] = fields.as_slice() else {
                return Err(format!("unreadable READY line: {ready}"));
            };
            let pid = pid.parse::<u32>().map_err(|e| format!("bad pid: {e}"))?;
            let fd = fd.parse::<i32>().map_err(|e| format!("bad fd: {e}"))?;
            if *state != "n/a" && *state != dumpable.state() {
                return Err(format!(
                    "H reports dumpable `{state}` but `{}` was asked for",
                    dumpable.state()
                ));
            }
            Ok(Self {
                proc,
                exe,
                pid,
                fd,
                dumpable: (*state).to_owned(),
                descendant_broken: false,
            })
        }

        /// The dumpable state H read back about itself.
        pub(crate) fn dumpable(&self) -> &str {
            &self.dumpable
        }

        /// Runs `probe` from a prober that stands as `from` to H.
        pub(crate) fn probe(&mut self, from: Role, probe: Probe) -> Result<Answer, String> {
            let text = match from {
                Role::Sibling => {
                    let role = format!("prober:{}:{}:{}", probe.id(), self.pid, self.fd);
                    let mut prober = Proc::spawn(&self.exe, &role, false)?;
                    let text = prober.expect("RESULT")?;
                    prober.wait()?;
                    text
                }
                Role::Descendant => {
                    if self.descendant_broken {
                        return Err("the descendant channel of this H failed earlier".to_owned());
                    }
                    let asked = self
                        .proc
                        .send(probe.id())
                        .and_then(|()| self.proc.expect("RESULT"));
                    self.descendant_broken = asked.is_err();
                    asked?
                }
            };
            Ok(Answer::parse(&text))
        }
    }

    /// One table row: `probe | from | H dumpable | result`.
    pub(crate) fn row(probe: Probe, from: Role, dumpable: &str, result: &str) -> String {
        format!(
            "{} | {} | {} | {}",
            probe.name(),
            from.name(),
            dumpable,
            result
        )
    }

    /// Runs the helper `role` (see `Proc::spawn`): `holder:<dumpable|nondumpable>` or
    /// `prober:<probe id>:<pid of H>:<fd of H>`.
    pub(crate) fn child_main(role: &str) -> Result<(), String> {
        let parts: Vec<&str> = role.split(':').collect();
        match parts.as_slice() {
            ["holder", word] => {
                let dumpable = Dumpable::parse(word).ok_or("unknown dumpable word")?;
                holder_main(dumpable)
            }
            ["prober", id, pid, fd] => {
                let probe = Probe::parse(id).ok_or("unknown probe")?;
                let pid = pid.parse::<u32>().map_err(|e| format!("bad pid: {e}"))?;
                let fd = fd.parse::<i32>().map_err(|e| format!("bad fd: {e}"))?;
                say(&format!("RESULT {}", probe.run(pid, fd).text()));
                Ok(())
            }
            _ => Err("unknown role".to_owned()),
        }
    }

    /// H: sets its dumpable flag and reads it back before it announces itself or starts a
    /// descendant, then runs each probe the test sends as a child of its own.
    fn holder_main(dumpable: Dumpable) -> Result<(), String> {
        // Resolved first: a later non-dumpable state must not get in the way.
        let exe = std::env::current_exe()
            .map_err(|e| format!("no path of the test binary: {}", errno_name(&e)))?;
        let (reader, _writer) = io::pipe().map_err(|e| format!("no pipe: {}", errno_name(&e)))?;
        let fd = reader.as_raw_fd();
        if dumpable == Dumpable::No {
            sys::set_non_dumpable()?;
        }
        let state = sys::dumpable_state()?;
        let pid = std::process::id();
        say(&format!("READY {pid} {fd} {state}"));
        for line in io::stdin().lock().lines() {
            let line = line.map_err(|e| format!("no stdin: {}", errno_name(&e)))?;
            if line == "quit" {
                break;
            }
            let probe = Probe::parse(&line).ok_or("unknown probe")?;
            let role = format!("prober:{}:{pid}:{fd}", probe.id());
            let mut prober = Proc::spawn(&exe, &role, false)?;
            let text = prober.expect("RESULT")?;
            prober.wait()?;
            say(&format!("RESULT {text}"));
        }
        Ok(())
    }

    #[allow(
        clippy::print_stdout,
        reason = "the helper processes answer on stdout, which the test that started them reads"
    )]
    fn say(line: &str) {
        println!("{MARK}{line}");
    }

    #[cfg(target_os = "linux")]
    mod sys {
        use std::fs::File;
        use std::io::{self, Read};
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

        use super::{Probe, errno_name};

        pub(super) const ALL: &[Probe] =
            &[Probe::Exe, Probe::Environ, Probe::Mem, Probe::PidfdGetfd];

        /// A syscall argument of 0, in the width the syscall wrappers read.
        const ZERO: libc::c_long = 0;

        #[allow(
            unsafe_code,
            reason = "PR_SET_DUMPABLE is the setting under test; there is no safe std call for it"
        )]
        pub(super) fn set_non_dumpable() -> Result<(), String> {
            // SAFETY: prctl(PR_SET_DUMPABLE, 0) takes integer arguments only and touches no memory.
            let ret = unsafe {
                libc::prctl(
                    libc::PR_SET_DUMPABLE,
                    libc::c_ulong::from(0_u8),
                    libc::c_ulong::from(0_u8),
                    libc::c_ulong::from(0_u8),
                    libc::c_ulong::from(0_u8),
                )
            };
            if ret == 0 {
                Ok(())
            } else {
                Err(format!(
                    "PR_SET_DUMPABLE failed: {}",
                    errno_name(&io::Error::last_os_error())
                ))
            }
        }

        #[allow(
            unsafe_code,
            reason = "PR_GET_DUMPABLE reads back the setting under test; there is no safe std call for it"
        )]
        pub(super) fn dumpable_state() -> Result<&'static str, String> {
            // SAFETY: prctl(PR_GET_DUMPABLE) takes integer arguments only and touches no memory.
            let ret = unsafe {
                libc::prctl(
                    libc::PR_GET_DUMPABLE,
                    libc::c_ulong::from(0_u8),
                    libc::c_ulong::from(0_u8),
                    libc::c_ulong::from(0_u8),
                    libc::c_ulong::from(0_u8),
                )
            };
            match ret {
                0 => Ok("no"),
                1 => Ok("yes"),
                2 => Ok("root-only"),
                other => Err(format!("PR_GET_DUMPABLE answered {other}")),
            }
        }

        pub(super) fn run(probe: Probe, pid: u32, fd: i32) -> Result<(), String> {
            match probe {
                Probe::Exe => std::fs::read_link(format!("/proc/{pid}/exe"))
                    .map(|_| ())
                    .map_err(|e| errno_name(&e)),
                Probe::Environ => {
                    let mut file =
                        File::open(format!("/proc/{pid}/environ")).map_err(|e| errno_name(&e))?;
                    // The bytes are dropped unseen: only whether the read is allowed matters.
                    let mut sink = [0_u8; 16];
                    file.read(&mut sink).map(|_| ()).map_err(|e| errno_name(&e))
                }
                Probe::Mem => File::open(format!("/proc/{pid}/mem"))
                    .map(|_| ())
                    .map_err(|e| errno_name(&e)),
                Probe::PidfdGetfd => pidfd_getfd(pid, fd),
            }
        }

        #[allow(
            unsafe_code,
            reason = "pidfd_open and pidfd_getfd have no libc wrapper, so the probe calls the raw syscalls"
        )]
        fn pidfd_getfd(pid: u32, fd: i32) -> Result<(), String> {
            let pid = libc::pid_t::try_from(pid).map_err(|e| e.to_string())?;
            // SAFETY: pidfd_open takes a pid and flags 0 as integers and no pointer; it returns a
            // new descriptor or -1.
            let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, libc::c_long::from(pid), ZERO) };
            let pidfd = own(raw)?;
            // SAFETY: pidfd_getfd takes a pidfd, a target fd and flags 0 as integers and no
            // pointer; it returns a new descriptor in this process or -1.
            let raw = unsafe {
                libc::syscall(
                    libc::SYS_pidfd_getfd,
                    libc::c_long::from(pidfd.as_raw_fd()),
                    libc::c_long::from(fd),
                    ZERO,
                )
            };
            // The copy of H's fd is closed at once and never read.
            own(raw).map(|_| ())
        }

        /// Wraps the descriptor a syscall returned, or names its errno. Must run right after the
        /// syscall, before anything else can change errno.
        #[allow(
            unsafe_code,
            reason = "the descriptor a syscall just returned is wrapped so that it is closed on drop"
        )]
        fn own(ret: libc::c_long) -> Result<OwnedFd, String> {
            if ret < 0 {
                return Err(errno_name(&io::Error::last_os_error()));
            }
            let fd = i32::try_from(ret).map_err(|_| "fd out of range".to_owned())?;
            // SAFETY: the kernel just returned `fd` as a new descriptor that nothing else owns.
            Ok(unsafe { OwnedFd::from_raw_fd(fd) })
        }
    }

    #[cfg(target_os = "macos")]
    mod sys {
        use std::io;

        use super::{Probe, errno_name};

        pub(super) const ALL: &[Probe] = &[Probe::Pidpath];

        /// There is no dumpable flag to set on macOS; the holder is never asked for one.
        pub(super) fn set_non_dumpable() -> Result<(), String> {
            Err("a non-dumpable holder is not measured on macOS".to_owned())
        }

        #[allow(
            clippy::unnecessary_wraps,
            reason = "same signature as the Linux version, which can fail"
        )]
        pub(super) fn dumpable_state() -> Result<&'static str, String> {
            Ok("n/a")
        }

        pub(super) fn run(probe: Probe, pid: u32, _fd: i32) -> Result<(), String> {
            match probe {
                Probe::Pidpath => pidpath(pid),
            }
        }

        #[allow(
            unsafe_code,
            reason = "proc_pidpath is the call under test; there is no safe std call for it"
        )]
        fn pidpath(pid: u32) -> Result<(), String> {
            let pid = libc::c_int::try_from(pid).map_err(|e| e.to_string())?;
            // The size of PROC_PIDPATHINFO_MAXSIZE; the path itself is dropped unseen.
            let mut buf = [0_u8; 4096];
            let len = u32::try_from(buf.len()).map_err(|e| e.to_string())?;
            // SAFETY: `buf` is valid for writes of `len` bytes, which is the size passed.
            let written = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), len) };
            if written > 0 {
                Ok(())
            } else {
                Err(errno_name(&io::Error::last_os_error()))
            }
        }
    }
}
