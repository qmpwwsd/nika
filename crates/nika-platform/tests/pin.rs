//! The pinned peer against real processes (E1.4 task 12, part A).
//!
//! The test binary starts itself again as the peer: a helper is an ignored test (a plain run
//! skips it) that a test picks by its name (`--ignored --exact <name>`), as `tests/pty.rs` does.
//! A helper tells what it saw through a file in its test's folder, written to a temporary name
//! and renamed, so a reader never sees half of it. Every wait is bounded, so no test hangs: a
//! helper that is never told to go ends by itself after [`rig::HOLD_CAP`].
//!
//! The `spike_` tests measure what each OS does with a peer that changes after it connects, and
//! print one row each, `spike <name> <os> <result>`, straight to stdout (not through libtest's
//! capture), so the row shows in a passing CI run. They assert only what the plan already relies
//! on. The Linux and Windows tests run only in CI.

#[cfg(unix)]
use std::fs;
#[cfg(windows)]
use std::io::Write;
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(windows)]
use std::process::Stdio;

#[cfg(unix)]
use nika_platform::procinfo::{PinnedPeer, executable};
use nika_platform::procinfo::{ProcError, clock_now, own_exe_realpath, start_time};
use nika_platform::testing::TempDir;

use rig::Reaper;

/// What every test shares: the bounded waits, the files helpers talk through, the child
/// processes, and a connection of the OS's kind (a socket on Unix, a named pipe on Windows).
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers: a step that fails fails its test, with its message"
)]
mod rig {
    use std::ffi::OsStr;
    use std::fs;
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    #[cfg(windows)]
    use std::fs::{File, OpenOptions};
    #[cfg(unix)]
    use std::os::unix::net::{UnixListener, UnixStream};
    #[cfg(windows)]
    use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
    #[cfg(windows)]
    use std::sync::mpsc;

    #[cfg(windows)]
    use ::windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE};
    #[cfg(windows)]
    use ::windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    #[cfg(windows)]
    use ::windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    #[cfg(windows)]
    use ::windows::core::PCWSTR;

    use nika_platform::procinfo::PinnedPeer;

    /// The longest wait for anything a helper does.
    pub(crate) const WAIT: Duration = Duration::from_secs(30);
    /// The longest a helper holds on for its stop file; a test that fails leaves nothing behind
    /// longer.
    pub(crate) const HOLD_CAP: Duration = Duration::from_secs(60);
    /// How often a wait looks again.
    const POLL: Duration = Duration::from_millis(20);
    /// What libtest takes before the arguments that are the helper's own: the program name is
    /// separate, then `--ignored --exact <name> --nocapture`.
    const LIBTEST_ARGS: usize = 4;

    /// The arguments of a helper that are its own.
    pub(crate) fn own_args() -> Vec<String> {
        std::env::args().skip(1 + LIBTEST_ARGS).collect()
    }

    /// What a child needs in its environment to start at all: on Windows `SystemRoot` (from this
    /// test's own environment; a process with no environment cannot be started there, os error
    /// 87), on Unix `SHELL`.
    #[cfg(windows)]
    fn base_env() -> Vec<(String, String)> {
        vec![(
            "SystemRoot".to_owned(),
            std::env::var("SystemRoot").unwrap(),
        )]
    }

    /// What a child needs in its environment to start at all (see the Windows one).
    #[cfg(unix)]
    fn base_env() -> Vec<(String, String)> {
        vec![("SHELL".to_owned(), "/bin/sh".to_owned())]
    }

    /// The command that runs the helper `helper` of the test binary `program` with `extra` as its
    /// own arguments. Its standard input and output are nothing; its errors reach the log of the
    /// run, which is where a helper that panics says why.
    pub(crate) fn command<I, S>(program: &Path, helper: &str, extra: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = Command::new(program);
        command
            .env_clear()
            .envs(base_env())
            .args(["--ignored", "--exact", helper, "--nocapture"])
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        command
    }

    /// The command that runs the helper `helper` of this test binary.
    pub(crate) fn own_command<I, S>(helper: &str, extra: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        command(&std::env::current_exe().unwrap(), helper, extra)
    }

    /// A child that is killed and reaped when this goes out of scope, so a failing test leaves
    /// no process behind.
    pub(crate) struct Reaper(pub(crate) Child);

    impl Drop for Reaper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Waits for `child` to end, at most [`WAIT`].
    pub(crate) fn wait_exit(child: &mut Child, what: &str) -> ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "{what} did not end within {WAIT:?}"
            );
            thread::sleep(POLL);
        }
    }

    /// Writes `text` to `path` through a temporary name, so a reader sees all of it or none.
    pub(crate) fn write_marker(path: &Path, text: &str) {
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, text).unwrap();
        fs::rename(&temporary, path).unwrap();
    }

    /// Waits for the file `path` and gives its text, at most [`WAIT`].
    pub(crate) fn wait_marker(path: &Path, what: &str) -> String {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Ok(text) = fs::read_to_string(path) {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "{what} did not come within {WAIT:?}"
            );
            thread::sleep(POLL);
        }
    }

    /// Holds until the file `path` is there, at most [`HOLD_CAP`].
    pub(crate) fn hold_until(path: &Path) {
        let deadline = Instant::now() + HOLD_CAP;
        while !path.exists() && Instant::now() < deadline {
            thread::sleep(POLL);
        }
    }

    /// One row of a spike's table, written straight to stdout so libtest does not hold it back.
    pub(crate) fn row(name: &str, result: &str) {
        let mut out = io::stdout().lock();
        writeln!(out, "spike {name} {} {result}", std::env::consts::OS).unwrap();
        out.flush().unwrap();
    }

    /// The server end of a connection: the end of a connection of the OS's kind that a child
    /// connects to, a socket in the test's folder on Unix and a named pipe on Windows.
    #[cfg(unix)]
    pub(crate) struct Server {
        listener: UnixListener,
        address: String,
    }

    /// The end of a connection a server accepted.
    #[cfg(unix)]
    pub(crate) type Conn = UnixStream;

    #[cfg(unix)]
    impl Server {
        pub(crate) fn new(dir: &Path) -> Self {
            let path = dir.join("s");
            let listener = UnixListener::bind(&path).unwrap();
            listener.set_nonblocking(true).unwrap();
            Self {
                listener,
                address: path.to_str().unwrap().to_owned(),
            }
        }

        /// What a child connects to.
        pub(crate) fn address(&self) -> &str {
            &self.address
        }

        /// Accepts the next client, waiting at most [`WAIT`].
        pub(crate) fn accept(&mut self) -> Conn {
            let deadline = Instant::now() + WAIT;
            let stream = loop {
                match self.listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "no client within {WAIT:?}");
                        thread::sleep(POLL);
                    }
                    Err(e) => panic!("accept failed: {e}"),
                }
            };
            // macOS gives an accepted socket the mode of the listener.
            stream.set_nonblocking(false).unwrap();
            stream
        }
    }

    /// Connects to `address` as a client.
    #[cfg(unix)]
    pub(crate) fn connect(address: &str) -> Conn {
        UnixStream::connect(address).unwrap()
    }

    /// The pin of the process at the other end of `conn`.
    #[cfg(unix)]
    pub(crate) fn pin(conn: &Conn) -> io::Result<PinnedPeer> {
        PinnedPeer::of_unix_stream(conn, nika_platform::procinfo::clock_now())
    }

    #[cfg(windows)]
    pub(crate) struct Server {
        address: String,
        instance: Option<OwnedHandle>,
    }

    /// The end of a connection a server accepted.
    #[cfg(windows)]
    pub(crate) type Conn = File;

    #[cfg(windows)]
    impl Server {
        #[allow(
            unsafe_code,
            reason = "CreateNamedPipeW takes the name as a raw pointer and returns a handle that is owned here"
        )]
        pub(crate) fn new(_dir: &Path) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos();
            let address = format!(r"\\.\pipe\nika-pin-{}-{nanos}", std::process::id());
            let wide: Vec<u16> = address.encode_utf16().chain(Some(0)).collect();
            let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
            // SAFETY: `wide` is NUL-terminated UTF-16 that outlives the call, which copies it;
            // no security attributes are passed, so the pipe has the default descriptor.
            let handle = unsafe {
                CreateNamedPipeW(
                    PCWSTR(wide.as_ptr()),
                    PIPE_ACCESS_DUPLEX,
                    mode,
                    1,
                    4096,
                    4096,
                    0,
                    None,
                )
            };
            assert!(
                !handle.is_invalid(),
                "CreateNamedPipeW failed: {}",
                io::Error::last_os_error()
            );
            // SAFETY: the handle is new, valid, and owned only here.
            let instance = unsafe { OwnedHandle::from_raw_handle(handle.0) };
            Self {
                address,
                instance: Some(instance),
            }
        }

        /// What a child connects to.
        pub(crate) fn address(&self) -> &str {
            &self.address
        }

        /// Accepts the client, waiting at most [`WAIT`]. The pipe has one instance, so it
        /// serves one client.
        pub(crate) fn accept(&mut self) -> Conn {
            let instance = self.instance.take().expect("a test pipe serves one client");
            let (sender, receiver) = mpsc::channel();
            // `ConnectNamedPipe` has no timeout of its own: it waits on a thread, and a client
            // that never comes leaves that thread behind for the end of the test binary.
            thread::spawn(move || {
                let result = connect_named_pipe(&instance);
                let _ = sender.send((instance, result));
            });
            let (instance, result) = receiver
                .recv_timeout(WAIT)
                .expect("no client within the wait");
            result.unwrap();
            File::from(instance)
        }
    }

    #[cfg(windows)]
    #[allow(
        unsafe_code,
        reason = "ConnectNamedPipe waits on a handle this function borrows"
    )]
    fn connect_named_pipe(instance: &OwnedHandle) -> ::windows::core::Result<()> {
        // SAFETY: `instance` is a pipe handle made without FILE_FLAG_OVERLAPPED and open for the
        // whole call; no OVERLAPPED is passed, so the call waits for a client.
        match unsafe { ConnectNamedPipe(HANDLE(instance.as_raw_handle()), None) } {
            // The client came before the server asked.
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
            other => other,
        }
    }

    /// Connects to `address` as a client.
    #[cfg(windows)]
    pub(crate) fn connect(address: &str) -> Conn {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(address)
            .unwrap()
    }

    /// The pin of the process at the other end of `conn`.
    #[cfg(windows)]
    pub(crate) fn pin(conn: &Conn) -> io::Result<PinnedPeer> {
        pin_accepted_at(conn, nika_platform::procinfo::clock_now())
    }

    /// The pin of the peer of `conn`, for a connection accepted at `accepted`.
    #[cfg(windows)]
    pub(crate) fn pin_accepted_at(
        conn: &Conn,
        accepted: nika_platform::procinfo::ProcStart,
    ) -> io::Result<PinnedPeer> {
        PinnedPeer::of_pipe(conn.as_handle(), accepted)
    }

    /// A program path as a row shows it: its file name, or the error.
    pub(crate) fn shown(result: &Result<PathBuf, nika_platform::procinfo::ProcError>) -> String {
        match result {
            Ok(path) => format!(
                "ok({})",
                path.file_name().map_or_else(
                    || "?".to_owned(),
                    |name| name.to_string_lossy().into_owned()
                )
            ),
            Err(e) => format!("Err({e:?})"),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The helpers: this binary run again.

/// Connects to the address in its first argument, waits for the file named by its second, and
/// ends. (A helper of the tests that need a peer that exits.)
#[test]
#[ignore = "helper process of the pin tests, started by them"]
fn pin_child_connect_then_exit() {
    let own = rig::own_args();
    let _conn = rig::connect(&own[0]);
    rig::hold_until(std::path::Path::new(&own[1]));
}

/// Connects to the address in its first argument, waits for the file named by its second, then
/// execs the program named by its third as the helper `pin_second_after_exec` with the files
/// named by its fourth and fifth. The connection stays open across the exec.
#[cfg(unix)]
#[test]
#[ignore = "helper process of the pin tests, started by them"]
#[allow(
    unsafe_code,
    reason = "fcntl takes the descriptor and plain flags, to keep the connection across the exec"
)]
fn pin_child_connect_then_exec() {
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;

    let own = rig::own_args();
    let conn = rig::connect(&own[0]);
    // SAFETY: `fcntl` with `F_SETFD` takes the descriptor of the open socket and plain flags.
    let rc = unsafe { libc::fcntl(conn.as_raw_fd(), libc::F_SETFD, 0) };
    assert_eq!(rc, 0, "clearing close-on-exec failed");
    rig::hold_until(std::path::Path::new(&own[1]));
    let failed = rig::command(
        std::path::Path::new(&own[2]),
        "pin_second_after_exec",
        [&own[3], &own[4]],
    )
    .exec();
    panic!("exec failed: {failed}");
}

/// What the program that took over the process says: its id and its program, to the file named by
/// its first argument; then it holds until the file named by its second.
#[cfg(unix)]
#[test]
#[ignore = "helper process of the pin tests, started by them"]
fn pin_second_after_exec() {
    let own = rig::own_args();
    rig::write_marker(
        std::path::Path::new(&own[0]),
        &format!(
            "pid:{}\nexe:{}",
            std::process::id(),
            std::env::current_exe().unwrap().display()
        ),
    );
    rig::hold_until(std::path::Path::new(&own[1]));
}

/// Opens the pipe named by its first argument, waits for the file named by its second, hands the
/// pipe to a new process as that process's standard input and ends at once. The new process is the
/// helper `pin_grandchild_hold` with the files named by its third and fourth arguments.
#[cfg(windows)]
#[test]
#[ignore = "helper process of the pin tests, started by them"]
fn pin_child_hand_pipe() {
    let own = rig::own_args();
    let pipe = rig::connect(&own[0]);
    rig::hold_until(std::path::Path::new(&own[1]));
    let grandchild = rig::own_command("pin_grandchild_hold", [&own[2], &own[3]])
        .stdin(Stdio::from(pipe))
        .spawn()
        .unwrap();
    // Dropping a `Child` neither waits for it nor ends it.
    drop(grandchild);
}

/// Reads one byte from the pipe it was given as its standard input, says which one it read and
/// who it is to the file named by its first argument, then holds until the file named by its
/// second. It ends by itself after [`rig::HOLD_CAP`], whatever happens to the test that started it.
#[cfg(windows)]
#[test]
#[ignore = "helper process of the pin tests, started by them"]
#[allow(
    clippy::exit,
    reason = "a watchdog ends this helper when its test is gone"
)]
fn pin_grandchild_hold() {
    use std::io::Read;

    let own = rig::own_args();
    std::thread::spawn(|| {
        std::thread::sleep(rig::HOLD_CAP);
        std::process::exit(1);
    });
    let mut byte = [0_u8; 1];
    std::io::stdin().read_exact(&mut byte).unwrap();
    rig::write_marker(
        std::path::Path::new(&own[0]),
        &format!("pid:{}\nbyte:{}", std::process::id(), byte[0]),
    );
    rig::hold_until(std::path::Path::new(&own[1]));
}

/// Connects to the address in its first argument, waits for the file named by its second, and
/// ends with exit code 259, the code Windows also gives for a process that still runs.
#[cfg(windows)]
#[test]
#[ignore = "helper process of the pin tests, started by them"]
#[allow(clippy::exit, reason = "the exit code is what this helper is for")]
fn pin_child_connect_then_exit_259() {
    let own = rig::own_args();
    let _conn = rig::connect(&own[0]);
    rig::hold_until(std::path::Path::new(&own[1]));
    std::process::exit(259);
}

// ---------------------------------------------------------------------------------------------
// Tests.

/// The pipe pin refuses a client that started after the accept. One tick before this process
/// started stands for that accept.
#[cfg(windows)]
#[test]
fn neg_a_pipe_client_that_started_after_the_accept_is_not_pinned() {
    let dir = TempDir::new().unwrap();
    let mut server = rig::Server::new(dir.path());
    let _client = rig::connect(server.address());
    let conn = server.accept();
    let mut before_this_process = start_time(std::process::id()).unwrap();
    before_this_process.0 -= 1;

    let got = rig::pin_accepted_at(&conn, before_this_process);

    assert_eq!(got.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
}

#[cfg(windows)]
#[test]
fn neg_a_process_that_exited_with_code_259_counts_as_gone() {
    let dir = TempDir::new().unwrap();
    let go = dir.path().join("go");
    let mut server = rig::Server::new(dir.path());
    let mut child = Reaper(
        rig::own_command(
            "pin_child_connect_then_exit_259",
            [server.address(), go.to_str().unwrap()],
        )
        .spawn()
        .unwrap(),
    );
    let conn = server.accept();
    let pin = rig::pin(&conn).unwrap();
    assert_eq!(pin.executable(), Ok(own_exe_realpath().unwrap()));

    rig::write_marker(&go, "go");
    let status = rig::wait_exit(&mut child.0, "the child");

    assert_eq!(status.code(), Some(259));
    assert_eq!(pin.executable(), Err(ProcError::Gone));
}

#[test]
fn pos_the_pin_of_a_connection_from_this_process_names_this_process() {
    let dir = TempDir::new().unwrap();
    let mut server = rig::Server::new(dir.path());
    let _client = rig::connect(server.address());
    let conn = server.accept();

    let pin = rig::pin(&conn).unwrap();

    assert_eq!(pin.pid(), std::process::id());
    assert_eq!(pin.start(), Some(start_time(std::process::id()).unwrap()));
    assert_eq!(pin.executable(), Ok(own_exe_realpath().unwrap()));
}

/// The app started normally: the program verified for its connection is the app's. The test
/// config's `app_exe` is this test binary.
#[test]
fn pos_the_app_started_normally_is_the_verified_app() {
    let dir = TempDir::new().unwrap();
    let mut server = rig::Server::new(dir.path());
    let _client = rig::connect(server.address());
    let conn = server.accept();
    let accepted = clock_now();

    let pin = rig::pin(&conn).unwrap();

    assert_eq!(
        pin.verified_program(accepted),
        Some(own_exe_realpath().unwrap())
    );
}

/// A peer that started after the accept cannot be the one that connected. The parent's start
/// stands for an accept that came before this process existed.
#[cfg(unix)]
#[test]
fn neg_a_program_started_after_the_accept_is_not_verified() {
    let dir = TempDir::new().unwrap();
    let mut server = rig::Server::new(dir.path());
    let _client = rig::connect(server.address());
    let conn = server.accept();
    let (_, before_this_process) =
        nika_platform::procinfo::parent_and_start(std::os::unix::process::parent_id()).unwrap();

    let pin = rig::pin(&conn).unwrap();

    assert_eq!(pin.verified_program(before_this_process), None);
}

/// A process that connects and then execs the app is not the verified app, although a lookup by
/// its id names the app. Linux has no exec marker (owner R-29, the S17 residual).
#[cfg(unix)]
#[test]
#[cfg_attr(
    target_os = "linux",
    ignore = "R-29: Linux has no exec marker, connect-then-exec is in the S17 residual"
)]
fn neg_connect_then_exec_the_app_is_not_the_verified_app() {
    let found = connect_then_exec(true);

    assert_eq!(found.by_pid, Ok(found.app.clone()), "a lookup by id");
    assert_ne!(found.verified, Some(found.app));
}

/// A peer that connected and then exited: the pin names a process that is gone, whether the exit
/// is not yet reaped (a zombie) or reaped.
#[cfg(unix)]
#[test]
fn neg_a_peer_that_exited_is_gone_or_refused() {
    for reaped in [false, true] {
        let dir = TempDir::new().unwrap();
        let mut server = rig::Server::new(dir.path());
        let go = dir.path().join("go");
        let mut child = Reaper(
            rig::own_command(
                "pin_child_connect_then_exit",
                [server.address(), go.to_str().unwrap()],
            )
            .spawn()
            .unwrap(),
        );
        let conn = server.accept();
        let pid = child.0.id();
        let pin = rig::pin(&conn).unwrap();
        assert_eq!(pin.pid(), pid);
        assert_eq!(pin.executable(), Ok(own_exe_realpath().unwrap()));

        rig::write_marker(&go, "go");
        // The child has ended when a lookup of it by id no longer finds it (a zombie is gone).
        let deadline = std::time::Instant::now() + rig::WAIT;
        while start_time(pid).is_ok() {
            assert!(
                std::time::Instant::now() < deadline,
                "the child did not end"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if reaped {
            rig::wait_exit(&mut child.0, "the child");
        }

        assert_eq!(pin.executable(), Err(ProcError::Gone), "reaped: {reaped}");
    }
}

/// A peer that exited before the accept: a pin is refused, or it names a process that is gone.
#[cfg(unix)]
#[test]
fn neg_a_peer_that_exited_before_the_accept_is_refused_or_gone() {
    let dir = TempDir::new().unwrap();
    let mut server = rig::Server::new(dir.path());
    let go = dir.path().join("go");
    rig::write_marker(&go, "go");
    let mut child = Reaper(
        rig::own_command(
            "pin_child_connect_then_exit",
            [server.address(), go.to_str().unwrap()],
        )
        .spawn()
        .unwrap(),
    );
    rig::wait_exit(&mut child.0, "the child");
    let conn = server.accept();

    if let Ok(pin) = rig::pin(&conn) {
        assert!(
            pin.executable().is_err(),
            "a gone peer must not name a program"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// The spikes.

/// What one run of the connect-then-exec spike found.
#[cfg(unix)]
struct Exec {
    /// The program the pin names before the exec, when it was pinned before.
    before: Option<Result<PathBuf, ProcError>>,
    /// The program the pin names after the exec.
    after: Result<PathBuf, ProcError>,
    /// What a lookup by the id names after the exec (the way E1.3 reads it).
    by_pid: Result<PathBuf, ProcError>,
    /// Whether the pin has a start.
    start: bool,
    /// The program the second image is, as a real path.
    app: PathBuf,
    /// The program the pin verifies after the exec.
    verified: Option<PathBuf>,
}

/// A child connects, then execs a copy of this test binary under another name as the helper
/// `pin_second_after_exec`. With `pin_first` the server accepts and pins before the child is told
/// to exec; without it the exec is done before the accept.
#[cfg(unix)]
#[allow(
    clippy::unwrap_used,
    reason = "a test helper: a step that fails fails its test"
)]
fn connect_then_exec(pin_first: bool) -> Exec {
    let dir = TempDir::new().unwrap();
    let second = dir.path().join("second");
    fs::copy(std::env::current_exe().unwrap(), &second).unwrap();
    let (go, done, stop) = (
        dir.path().join("go"),
        dir.path().join("exec-done"),
        dir.path().join("stop"),
    );
    let mut server = rig::Server::new(dir.path());
    let child = Reaper(
        rig::own_command(
            "pin_child_connect_then_exec",
            [
                server.address(),
                go.to_str().unwrap(),
                second.to_str().unwrap(),
                done.to_str().unwrap(),
                stop.to_str().unwrap(),
            ],
        )
        .spawn()
        .unwrap(),
    );
    let child_pid = child.0.id();

    let mut before = None;
    let mut early: Option<(rig::Conn, PinnedPeer)> = None;
    if pin_first {
        let conn = server.accept();
        let pin = rig::pin(&conn).unwrap();
        assert_eq!(pin.pid(), child_pid);
        before = Some(pin.executable());
        early = Some((conn, pin));
    }
    rig::write_marker(&go, "go");
    let said = rig::wait_marker(&done, "the exec");
    assert!(
        said.starts_with(&format!("pid:{child_pid}\n")),
        "the exec kept the process id: {said}"
    );
    let (_conn, pin) = early.unwrap_or_else(|| {
        let conn = server.accept();
        let pin = rig::pin(&conn).unwrap();
        (conn, pin)
    });
    assert_eq!(pin.pid(), child_pid);
    let found = Exec {
        before,
        after: pin.executable(),
        by_pid: executable(child_pid),
        start: pin.start().is_some(),
        app: fs::canonicalize(&second).unwrap(),
        verified: pin.verified_program(clock_now()),
    };
    rig::write_marker(&stop, "stop");
    drop(child);
    found
}

/// What one run of the connect-then-exec spike found, as a part of its row.
#[cfg(unix)]
fn exec_row(order: &str, found: &Exec) -> String {
    format!(
        "{order}[pin_before_exec={} pin_after_exec={} by_pid_after_exec={} pin_start={}]",
        found
            .before
            .as_ref()
            .map_or_else(|| "n/a".to_owned(), rig::shown),
        rig::shown(&found.after),
        rig::shown(&found.by_pid),
        found.start,
    )
}

/// A process that connects and then execs another program: what the pin says of it after the
/// exec. macOS: an error, the audit token no longer names the program. Linux: the new program,
/// the residual the owner accepts (R-29): recorded, not asserted. Windows has no exec and runs
/// `spike_handle_handed_to_a_child_then_exit` instead.
#[cfg(unix)]
#[test]
fn spike_connect_then_exec_pin_result() {
    let own = own_exe_realpath().unwrap();

    // The exec after the accept (the pin was taken first), and the exec before it.
    let pinned_first = connect_then_exec(true);
    let exec_first = connect_then_exec(false);
    rig::row(
        "connect_then_exec_pin_result",
        &format!(
            "{} {}",
            exec_row("accept_then_exec", &pinned_first),
            exec_row("exec_then_accept", &exec_first)
        ),
    );

    // What the plan relies on: before the exec the pin names the connecting program ...
    assert_eq!(pinned_first.before, Some(Ok(own)));
    // ... and on macOS it names nothing after the exec.
    #[cfg(target_os = "macos")]
    assert!(
        pinned_first.after.is_err(),
        "macOS: the pin must not name a program after the exec: {:?}",
        pinned_first.after
    );
}

/// Windows has no exec: the row says so and the measurement is the handed-handle test.
#[cfg(windows)]
#[test]
fn spike_connect_then_exec_pin_result() {
    rig::row(
        "connect_then_exec_pin_result",
        "n/a: Windows has no exec, spike_handle_handed_to_a_child_then_exit measures the handed handle",
    );
}

/// A client opens the pipe, hands it to another process and exits: the pin, taken while the client
/// ran, names the gone client, and the program check fails; the pipe still works in the other
/// process.
#[cfg(windows)]
#[test]
fn spike_handle_handed_to_a_child_then_exit() {
    let dir = TempDir::new().unwrap();
    let (go, held, stop) = (
        dir.path().join("go"),
        dir.path().join("held"),
        dir.path().join("stop"),
    );
    let mut server = rig::Server::new(dir.path());
    let mut child = Reaper(
        rig::own_command(
            "pin_child_hand_pipe",
            [
                server.address(),
                go.to_str().unwrap(),
                held.to_str().unwrap(),
                stop.to_str().unwrap(),
            ],
        )
        .spawn()
        .unwrap(),
    );
    let mut conn = server.accept();
    let pin = rig::pin(&conn).unwrap();
    assert_eq!(pin.pid(), child.0.id());
    let before = pin.executable();

    rig::write_marker(&go, "go");
    rig::wait_exit(&mut child.0, "the client");
    let after = pin.executable();

    // The pipe lives on in the process that was handed it.
    conn.write_all(&[7]).unwrap();
    let said = rig::wait_marker(&held, "the process holding the pipe");
    rig::write_marker(&stop, "stop");

    rig::row(
        "handle_handed_to_a_child_then_exit",
        &format!(
            "pin_before_exit={} pin_after_exit={} pinned_pid={} pipe_holder_says=[{}]",
            rig::shown(&before),
            rig::shown(&after),
            pin.pid(),
            said.replace('\n', " "),
        ),
    );
    assert_eq!(before, Ok(own_exe_realpath().unwrap()));
    assert_eq!(after, Err(ProcError::Gone));
    // neg_connect_then_exec_the_app_is_not_the_verified_app, the Windows form.
    assert_eq!(pin.verified_program(clock_now()), None);
    assert!(
        !said.starts_with(&format!("pid:{}\n", pin.pid())),
        "another process holds the pipe: {said}"
    );
}

/// Linux: whether `SO_PEERPIDFD` works on this kernel, or the pin falls back to `pidfd_open`.
/// Either way the pin of a connection from this process names this process.
#[cfg(target_os = "linux")]
#[test]
#[allow(
    unsafe_code,
    reason = "SO_PEERPIDFD is read with getsockopt into an integer this test owns"
)]
fn spike_peerpidfd_available() {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    let dir = TempDir::new().unwrap();
    let mut server = rig::Server::new(dir.path());
    let _client = rig::connect(server.address());
    let conn = server.accept();

    let mut pidfd: libc::c_int = -1;
    let mut len = libc::socklen_t::try_from(std::mem::size_of::<libc::c_int>()).unwrap();
    // SAFETY: `pidfd` is writable for `len` bytes and `len` is a live in-out pointer, both for
    // the length of the call; the socket is open.
    let rc = unsafe {
        libc::getsockopt(
            conn.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERPIDFD,
            (&raw mut pidfd).cast(),
            &raw mut len,
        )
    };
    let probe = if rc == 0 && pidfd >= 0 {
        // SAFETY: the call succeeded and returned a new descriptor that nothing else owns.
        drop(unsafe { OwnedFd::from_raw_fd(pidfd) });
        "SO_PEERPIDFD works (the pin uses the pidfd the socket gives)".to_owned()
    } else {
        format!(
            "SO_PEERPIDFD unavailable: {} (the pin falls back to pidfd_open and the start check)",
            std::io::Error::last_os_error()
        )
    };

    let pin = rig::pin(&conn).unwrap();
    rig::row(
        "peerpidfd_available",
        &format!(
            "{probe}; pin_pid_is_own={} pin_exe={} pin_start={}",
            pin.pid() == std::process::id(),
            rig::shown(&pin.executable()),
            pin.start().is_some(),
        ),
    );
    assert_eq!(pin.pid(), std::process::id());
    assert_eq!(pin.executable(), Ok(own_exe_realpath().unwrap()));
}

/// Only Linux has `SO_PEERPIDFD`: the row says so.
#[cfg(not(target_os = "linux"))]
#[test]
fn spike_peerpidfd_available() {
    rig::row("peerpidfd_available", "n/a: only Linux has SO_PEERPIDFD");
}
