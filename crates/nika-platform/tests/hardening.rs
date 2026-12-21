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
//!
//! The Windows tests write one line for each probe straight to the stdout handle (which the test
//! runner does not capture, so a passing run shows it too): `probe <name> <right> granted|refused`.
//! `granted` is an `ok` answer of the prober and `refused` an `access denied`; any other answer is
//! written as `unreadable`, with a `note` line that holds it, and fails the test. For the pipe
//! measures of the token's default DACL `granted` means that the pipe still works.
//!
//! A line `note <name> <text>` is a fact that is not a probe: a measure that is read by a person
//! (`second-pass`, which names the step of a second `harden_host` and the thread it concerns), or
//! the reason a helper could not start (`holder-failed`).

use nika_platform::channel::{ServerCheck, SiblingExeCheck, connect_checked};
#[cfg(not(windows))]
use nika_platform::hardening::HardeningError;
use nika_platform::hardening::{HardeningPolicy, harden_host};
use nika_platform::procinfo::{own_exe_realpath, start_time};
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;

use harness::Helper;
#[cfg(windows)]
use harness::{check, check_host, check_process, check_thread, report};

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
const DENIED_RIGHTS: [&str; 6] = [
    "vm-operation",
    "vm-read",
    "vm-write",
    "dup-handle",
    "create-thread",
    "create-process",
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

/// The rights the descriptor adds to the six of `DENIED_RIGHTS`: suspend and resume (R2), and
/// `WRITE_DAC` and `WRITE_OWNER`, which the owner's implicit rights and the user's entry would
/// otherwise leave (R4).
#[cfg(windows)]
const ADDED_RIGHTS: [&str; 3] = ["suspend-resume", "write-dac", "write-owner"];

/// What a client of the host reads it with (S10): the host must stay open for these.
#[cfg(windows)]
const KEPT_RIGHTS: [&str; 2] = ["query-limited", "synchronize"];

/// The rights on a thread of the host that a same-user process must not get (R3).
#[cfg(windows)]
const DENIED_THREAD_RIGHTS: [&str; 3] = [
    "thread-set-context",
    "thread-suspend-resume",
    "thread-write-dac",
];

/// Every right of the host's process that must be refused.
#[cfg(windows)]
fn all_denied() -> Vec<&'static str> {
    DENIED_RIGHTS.into_iter().chain(ADDED_RIGHTS).collect()
}

/// Item 4: a handle opened before `harden_host` runs. The host is started suspended through the
/// descriptor of the start path (a test-only start that is never resumed), so not one instruction
/// of it has run when the prober asks.
#[cfg(windows)]
#[test]
fn neg_early_handle_before_hardening_is_refused() {
    use nika_platform::testing::windows::EarlyHost;

    // The control: the same start with no descriptor leaves every right open, so a refusal below
    // comes from the descriptor.
    let open = EarlyHost::start(false).unwrap();
    check_process("early-no-descriptor", open.pid(), &all_denied(), "ok");
    let thread = (open.pid(), open.thread_id());
    check_thread("early-no-descriptor", thread, &DENIED_THREAD_RIGHTS, "ok");
    drop(open);

    let early = EarlyHost::start(true).unwrap();
    // Measured only: the DACL the start gave, beside the one `harden_host` would set. `yes` twice
    // means that the first `harden_host` of a real host finds the DACL and does not write it.
    for field in early.dacl_trace().split(' ') {
        harness::note("early", field);
    }
    check_process("early", early.pid(), &all_denied(), "denied");
    check_process("early", early.pid(), &KEPT_RIGHTS, "ok");
    let thread = (early.pid(), early.thread_id());
    check_thread("early", thread, &DENIED_THREAD_RIGHTS, "denied");
    check_thread("early", thread, &["thread-query-limited"], "ok");
}

/// R4: the owner's implicit `READ_CONTROL | WRITE_DAC` is what lets a program of the user rewrite
/// the DACL, so an OWNER RIGHTS entry that grants the two query and wait rights only takes it away.
#[cfg(windows)]
#[test]
fn neg_write_dac_is_refused() {
    let mut open = Helper::holder("none", &[]);
    check_host("no-policy", &mut open, &["write-dac"], "ok");

    let mut host = Helper::holder("dacl", &[]);
    check_host("host", &mut host, &["write-dac"], "denied");
    // Measured only: the user's entry grants `READ_CONTROL`, so the DACL can still be read.
    report("host", "read-control", &host.probe("read-control"));
}

/// R2: no suspending the host, and no debugger attached to it. The control attaches to a host with
/// no policy and lets go again at once.
#[cfg(windows)]
#[test]
fn neg_suspend_resume_and_debug_attach_are_refused() {
    let rights = ["suspend-resume", "all-access", "debug-attach"];
    let mut open = Helper::holder("none", &[]);
    check_host("no-policy", &mut open, &rights, "ok");

    let mut host = Helper::holder("dacl", &[]);
    check_host("host", &mut host, &rights, "denied");
}

/// R3, the threads of the host. A thread that existed when `harden_host` ran has its own DACL set
/// by it. A thread made later takes the token's default DACL, which this build does not set (see
/// `spike_token_default_dacl_for_new_threads`), so its answer is measured and not asserted. The
/// initial thread of a started host is in `neg_early_handle_before_hardening_is_refused`.
#[cfg(windows)]
#[test]
fn neg_thread_set_context_and_suspend_are_refused() {
    let mut open = Helper::holder("none", &[]);
    for class in ["existing", "new"] {
        let name = format!("no-policy-{class}");
        for right in DENIED_THREAD_RIGHTS {
            check(&name, right, &open.probe_thread(right, class), "ok");
        }
    }

    let mut host = Helper::holder("dacl", &[]);
    for right in DENIED_THREAD_RIGHTS {
        check(
            "host-existing",
            right,
            &host.probe_thread(right, "existing"),
            "denied",
        );
    }
    let kept = host.probe_thread("thread-query-limited", "existing");
    check("host-existing", "thread-query-limited", &kept, "ok");
    for right in DENIED_THREAD_RIGHTS {
        report("host-new", right, &host.probe_thread(right, "new"));
    }
}

/// `PROCESS_CREATE_PROCESS` is what a child needs to name the host as its parent, and
/// `WRITE_OWNER` is what makes the user the owner of what it owns.
#[cfg(windows)]
#[test]
fn neg_create_process_and_write_owner_are_refused() {
    let rights = ["create-process", "write-owner"];
    let mut open = Helper::holder("none", &[]);
    check_host("no-policy", &mut open, &rights, "ok");

    let mut host = Helper::holder("dacl", &[]);
    check_host("host", &mut host, &rights, "denied");
}

/// Every upgrade keeps what a client of the host reads it with (S10): its start time, its program
/// and whether it still runs (`PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE`), and the sibling
/// check that connects to it.
#[cfg(windows)]
#[test]
fn pos_client_live_host_check_still_reads_the_host() {
    let temp = TempDir::new().unwrap();
    let endpoint = harness::endpoint_in(&temp);
    let mut host = Helper::holder("dacl", &[]);
    host.listen(&endpoint);
    check_host("host", &mut host, &KEPT_RIGHTS, "ok");
    // Measured only: no client step reads the DACL.
    report("host", "read-control", &host.probe("read-control"));

    let start = start_time(host.pid).unwrap();
    let exe = own_exe_realpath().unwrap();
    assert_eq!(
        nika_platform::procinfo::executable(host.pid),
        Ok(exe.clone())
    );
    let check = SiblingExeCheck::new(exe);
    assert_eq!(check.is_live_host(host.pid, start), Ok(true));
    let me = current_owner().unwrap();
    drop(connect_checked(&endpoint, &me, &check).unwrap());
}

/// `harden_host` runs again in a host that already has the descriptor from its start (the real
/// host gets it at creation and from `harden_host`), so a second call must change nothing.
#[cfg(windows)]
#[test]
fn pos_hardening_twice_gives_the_same_host() {
    let mut host = Helper::holder("dacl-twice", &[]);
    check_host("twice", &mut host, &all_denied(), "denied");
    check_host("twice", &mut host, &KEPT_RIGHTS, "ok");
    for right in DENIED_THREAD_RIGHTS {
        check(
            "twice-existing",
            right,
            &host.probe_thread(right, "existing"),
            "denied",
        );
    }
}

/// A thread that has another DACL than the one `harden_host` sets, and that refuses a rewrite of
/// it, is not a hardened thread: `harden_host` must fail and not pass it. The thread of the
/// helper refuses `WRITE_DAC` and `THREAD_SET_CONTEXT` and grants `THREAD_SUSPEND_RESUME`, so
/// neither a refusal of the rewrite nor of one of the two denied rights shows that this process
/// set its DACL. The control has another DACL as well, but one that can be rewritten: there
/// `harden_host` rewrites it and answers `ok`, so the refusal below comes from the thread and not
/// from the helper.
#[cfg(windows)]
#[test]
fn neg_a_thread_with_another_dacl_that_refuses_a_rewrite_fails_the_hardening() {
    let writable = Helper::run_role("foreign-thread:writable");
    check("foreign-thread-writable", "harden-host", &writable, "ok");
    let refusing = Helper::run_role("foreign-thread:refusing");
    check(
        "foreign-thread-refusing",
        "harden-host",
        &refusing,
        "denied",
    );
}

/// Measures the token's default DACL as the way to protect threads made after `harden_host`: a
/// helper process (not a host) sets it, and then makes a thread, a pipe, a named pipe and a child.
/// The default DACL is what every object made without a descriptor gets, in the host and in every
/// agent, which copies the token. A deny of a thread right is a deny of another right on a pipe
/// (`THREAD_SUSPEND_RESUME` is `FILE_WRITE_DATA`), so the pipe lines are the ones to read: for them
/// `granted` means that the pipe still works. Never fails: it measures.
#[cfg(windows)]
#[test]
fn spike_token_default_dacl_for_new_threads() {
    for variant in ["narrow", "full"] {
        let name = format!("token-default-{variant}");
        let answer = Helper::run_role(&format!("token-default:{variant}"));
        for field in answer.split(' ') {
            match field.split_once('=') {
                Some((right, word)) => report(&name, right, word),
                None => harness::note(&name, field),
            }
        }
    }
}

/// Measures what each step of a second `harden_host` finds, in a helper that runs the way H does
/// (on a thread libtest made, not the first one). The line has the answer of the first call and of
/// the second, the DACL of the process, and for the process and for every thread whether it has the
/// DACL already, what opening it for `WRITE_DAC`, `READ_CONTROL` and the two denied rights gives,
/// and what writing its DACL again gives. `pos_hardening_twice_gives_the_same_host` asserts the
/// result; this prints the reason, so a failure there is read from here and not guessed. Never
/// fails: it measures.
#[cfg(windows)]
#[test]
fn spike_second_pass_trace() {
    let answer = Helper::run_role("second-pass");
    for field in answer.split(' ').filter(|field| !field.is_empty()) {
        harness::note("second-pass", field);
    }
}

/// R5, measured and not asserted: a child of an agent starts a process with
/// `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` naming a process outside the agent's job. `granted`
/// below means that the new process is not in the job, which is an identity residual for ADR 0023
/// (E6 S16 owns the fix).
#[cfg(windows)]
#[test]
fn spike_parent_attribute_moves_a_child_out_of_its_job() {
    use nika_platform::procinfo::{JobHandle, ProcessHandle};

    let name = "parent-attribute";
    let job = JobHandle::create().unwrap();
    let mut agent = Helper::spawn(&format!("parent-attr:{}", std::process::id()), &[]);
    assert_eq!(agent.line(), "READY");
    if let Err(e) = job.assign(&agent.process_handle()) {
        harness::note(name, &format!("the agent could not be put in a job: {e}"));
        return;
    }
    agent.send("go");
    let answer = agent.line();
    let child = answer
        .strip_prefix("RESULT ")
        .and_then(|pid| pid.parse::<u32>().ok());
    let Some(child) = child.and_then(|pid| ProcessHandle::open(pid).ok()) else {
        harness::note(name, &format!("no child to ask about: {answer}"));
        return;
    };
    let inside = job.contains(&child).unwrap();
    report(name, "escape-job", if inside { "denied" } else { "ok" });
    agent.send("done");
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
            if let Some(failed) = ready.strip_prefix("FAILED ") {
                let (why, trace) = failed.split_once(" | ").unwrap_or((failed, ""));
                #[cfg(windows)]
                {
                    note("holder-failed", why);
                    for field in trace.split(' ').filter(|field| !field.is_empty()) {
                        note("holder-failed", field);
                    }
                }
                #[cfg(not(windows))]
                let _ = trace;
                panic!("the holder could not apply its policy {policy}: {why}");
            }
            let fields: Vec<&str> = ready.split(' ').collect();
            let ["READY", pid, fd] = fields.as_slice() else {
                panic!("unreadable READY line: {ready}");
            };
            host.pid = pid.parse().unwrap();
            host.fd = fd.parse().unwrap();
            host
        }

        /// Starts the helper `role` and does not read anything from it.
        pub(crate) fn spawn(role: &str, env: &[(&str, &str)]) -> Self {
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
        pub(crate) fn line(&self) -> String {
            self.lines
                .recv_timeout(WAIT)
                .unwrap_or_else(|e| panic!("no line from a helper: {e}"))
        }

        /// Writes one line to the helper's stdin.
        #[cfg(windows)]
        pub(crate) fn send(&mut self, command: &str) {
            let stdin = self.stdin.as_mut().unwrap();
            writeln!(stdin, "{command}").unwrap();
            stdin.flush().unwrap();
        }

        /// The answer of the helper `role` that answers once: the text after `RESULT `.
        #[cfg(windows)]
        pub(crate) fn run_role(role: &str) -> String {
            let helper = Self::spawn(role, &[]);
            let line = helper.line();
            let Some(result) = line.strip_prefix("RESULT ") else {
                panic!("unreadable answer: {line}");
            };
            result.to_owned()
        }

        /// A second handle to the helper's process, which a job accepts.
        #[cfg(windows)]
        pub(crate) fn process_handle(&self) -> nika_platform::procinfo::ProcessHandle {
            use std::os::windows::io::AsHandle;

            nika_platform::procinfo::ProcessHandle::duplicate(self.child.as_handle()).unwrap()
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

        /// What a child of H finds with the thread probe `id` on the threads of `class`:
        /// `existing` (every thread H had when it announced itself) or `new` (one made after).
        #[cfg(windows)]
        pub(crate) fn probe_thread(&mut self, id: &str, class: &str) -> String {
            self.ask(&format!("probe-thread {id} {class}"))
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
            #[cfg(windows)]
            ["token-default", variant] => say(&format!(
                "RESULT {}",
                nika_platform::testing::windows::measure_token_default_dacl(*variant == "full")
            )),
            #[cfg(windows)]
            ["second-pass"] => say(&format!(
                "RESULT {}",
                nika_platform::testing::windows::trace_second_pass()
            )),
            #[cfg(windows)]
            ["foreign-thread", variant] => say(&format!(
                "RESULT {}",
                nika_platform::testing::windows::harden_beside_foreign_thread(
                    *variant == "refusing"
                )
            )),
            #[cfg(windows)]
            ["parent-attr", outside] => parent_attr_main(outside.parse().unwrap()),
            _ => panic!("unknown role {role}"),
        }
    }

    /// The agent of the parent-attribute spike: told to go, it starts a child that names a process
    /// outside its job as its parent, says the child's pid and ends the child when told to.
    #[cfg(windows)]
    fn parent_attr_main(outside: u32) {
        use nika_platform::testing::windows::ParentChild;

        say("READY");
        let mut lines = io::stdin().lock().lines();
        let _go = lines.next();
        match ParentChild::start(outside) {
            Ok(child) => {
                say(&format!("RESULT {}", child.pid()));
                let _done = lines.next();
            }
            Err(e) => say(&format!("RESULT error{:?}", e.raw_os_error())),
        }
    }

    /// Applies the policy `policy` to this process, as H does before it announces itself. The
    /// error names the pass that failed, so a test log tells a first call from a second.
    fn apply_policy(policy: &str) -> Result<(), String> {
        let (policy, times) = match policy {
            "none" => (HardeningPolicy::None, 1),
            "dacl" => (HardeningPolicy::WindowsDacl, 1),
            "dacl-twice" => (HardeningPolicy::WindowsDacl, 2),
            other => panic!("unknown policy {other}"),
        };
        for pass in 1..=times {
            harden_host(policy).map_err(|e| format!("pass {pass} of {times}: {e:?}"))?;
        }
        Ok(())
    }

    /// H: applies the policy before it announces itself, holds a descriptor open and runs the
    /// commands the test sends, until its stdin closes. A policy that fails is answered with one
    /// `FAILED` line and, on Windows, the trace of a second call, so the test log says which
    /// step it was.
    fn holder_main(policy: &str) {
        if let Err(why) = apply_policy(policy) {
            #[cfg(windows)]
            let trace = nika_platform::testing::windows::trace_second_pass();
            #[cfg(not(windows))]
            let trace = String::new();
            say(&format!("FAILED {why} | {trace}"));
            return;
        }
        #[cfg(windows)]
        let mut threads = threads::Threads::at_ready();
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
            } else if let Some(spec) = line.strip_prefix("probe-thread ") {
                #[cfg(windows)]
                say(&format!("RESULT {}", threads.probe(spec)));
                #[cfg(not(windows))]
                panic!("no thread probes on this system: {spec}");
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

    /// The threads of H: those it had when it announced itself, and one it makes later.
    #[cfg(windows)]
    mod threads {
        use std::sync::mpsc;
        use std::thread;

        use nika_platform::testing::windows::{current_thread_id, thread_ids};

        use super::Helper;

        pub(super) struct Threads {
            existing: Vec<u32>,
            new: Option<u32>,
        }

        impl Threads {
            /// Takes the threads that exist now, which is after the policy was applied.
            pub(super) fn at_ready() -> Self {
                Self {
                    existing: thread_ids().unwrap(),
                    new: None,
                }
            }

            /// `spec` is `<probe id> <class>`. The answer is one word: for `existing` the word every
            /// thread that is still there gave, or `mixed-` and the words.
            pub(super) fn probe(&mut self, spec: &str) -> String {
                let Some((id, class)) = spec.split_once(' ') else {
                    panic!("unreadable thread probe {spec}");
                };
                let tids = match class {
                    "existing" => self.existing.clone(),
                    "new" => vec![self.new_thread()],
                    other => panic!("unknown thread class {other}"),
                };
                let words: Vec<String> = tids.iter().map(|tid| run_prober(id, *tid)).collect();
                aggregate(&words)
            }

            /// A thread made after the policy was applied, made once and kept until H ends.
            fn new_thread(&mut self) -> u32 {
                *self.new.get_or_insert_with(|| {
                    let (tx, rx) = mpsc::channel();
                    thread::spawn(move || {
                        tx.send(current_thread_id()).unwrap();
                        loop {
                            thread::park();
                        }
                    });
                    rx.recv().unwrap()
                })
            }
        }

        /// What a child of H finds with the thread probe `id` on thread `tid` of H.
        fn run_prober(id: &str, tid: u32) -> String {
            let role = format!("prober:{id}:{}:{tid}", std::process::id());
            let line = Helper::spawn(&role, &[]).line();
            line.strip_prefix("RESULT ").unwrap().to_owned()
        }

        /// One word for the answers: a thread that ended meanwhile (`gone`) says nothing.
        fn aggregate(words: &[String]) -> String {
            let live: Vec<&String> = words.iter().filter(|w| w.as_str() != "gone").collect();
            let Some(first) = live.first() else {
                return "no-threads".to_owned();
            };
            if live.iter().all(|w| w == first) {
                (*first).clone()
            } else {
                let all: Vec<&str> = live.iter().map(|w| w.as_str()).collect();
                format!("mixed-{}", all.join(","))
            }
        }
    }

    /// Writes the line of a probe straight to the stdout handle, which the test runner does not
    /// capture, so a passing run shows it: `probe <name> <right> granted|refused`. An answer other
    /// than `ok` and `denied` is `unreadable`, with a `note` line that holds it.
    #[cfg(windows)]
    pub(crate) fn report(name: &str, right: &str, word: &str) {
        let verdict = match word {
            "ok" => "granted",
            "denied" => "refused",
            _ => "unreadable",
        };
        let mut out = io::stdout().lock();
        writeln!(out, "probe {name} {right} {verdict}").unwrap();
        if verdict == "unreadable" {
            writeln!(out, "note {name} {right} answer={word}").unwrap();
        }
    }

    /// Writes a `note` line: something that is not a probe.
    #[cfg(windows)]
    pub(crate) fn note(name: &str, text: &str) {
        writeln!(io::stdout().lock(), "note {name} {text}").unwrap();
    }

    /// Reports the probe and fails unless the answer is `want`.
    #[cfg(windows)]
    pub(crate) fn check(name: &str, right: &str, got: &str, want: &str) {
        report(name, right, got);
        assert_eq!(got, want, "{name} {right}");
    }

    /// Each of `rights` on process `pid`, asked by a process that is no child of it.
    #[cfg(windows)]
    pub(crate) fn check_process(name: &str, pid: u32, rights: &[&str], want: &str) {
        for right in rights {
            let got = probe_pid(right, pid, 0);
            check(name, right, &got, want);
        }
    }

    /// Each of `rights` on thread `tid` of process `pid`, as `(pid, tid)`.
    #[cfg(windows)]
    pub(crate) fn check_thread(name: &str, (pid, tid): (u32, u32), rights: &[&str], want: &str) {
        for right in rights {
            let got = probe_pid(right, pid, i32::try_from(tid).unwrap());
            check(name, right, &got, want);
        }
    }

    /// Each of `rights` on the holder `host`, asked by a child of it.
    #[cfg(windows)]
    pub(crate) fn check_host(name: &str, host: &mut Helper, rights: &[&str], want: &str) {
        for right in rights {
            let got = host.probe(right);
            check(name, right, &got, want);
        }
    }

    /// What a fresh prober finds with `id` on `pid` (and thread `n` for a thread probe).
    #[cfg(windows)]
    fn probe_pid(id: &str, pid: u32, n: i32) -> String {
        let line = Helper::spawn(&format!("prober:{id}:{pid}:{n}"), &[]).line();
        let Some(word) = line.strip_prefix("RESULT ") else {
            panic!("unreadable answer: {line}");
        };
        word.to_owned()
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
    /// Asks for `id` on `pid` with the prober that `nika-cli`'s tests use too, or, for a thread
    /// probe, for `id` on the thread `n`. The helper process that calls this loses its debug
    /// privilege.
    pub(crate) fn run(id: &str, pid: u32, n: i32) -> String {
        if id.starts_with("thread-") {
            nika_platform::testing::windows::probe_thread(id, u32::try_from(n).unwrap())
        } else {
            nika_platform::testing::windows::probe_process(id, pid)
        }
    }
}
