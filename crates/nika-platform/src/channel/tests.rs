//! Tests of the local channel. They run on the OS they are built for: macOS locally, Linux and
//! Windows in CI. The pipe-name rules are pure functions and run everywhere.
//!
//! A helper child is this test binary run again on one of the `#[ignore]`d `helper_…` tests below:
//! it reads an endpoint from the first line of its stdin (never env or argv), says it is ready,
//! and then blocks on stdin until the parent closes the pipe. No test sleeps for timing: the
//! parent waits for the ready line.
//!
//! Sockets live in a private folder inside the test's own `TempDir`; pipes get a name of the form
//! `\\.\pipe\nika-test-<16 hex>`. No test touches nika's real folders or its real pipe name.

#[cfg(unix)]
mod shutdown;
mod until;
#[cfg(unix)]
mod waits;
#[cfg(windows)]
mod windows;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::{
    Accepted, ChannelError, Conn, Endpoint, Listener, forget_pipe_name, pipe_name_from_file,
    suffixed_pipe_name, wait_millis,
};
use crate::private_fs::{FsError, ensure_private_dir, write_private_atomic};
#[cfg(windows)]
use crate::procinfo::JobHandle;
use crate::procinfo::{clock_now, start_time};
use crate::testing::TempDir;
use crate::user::{Owner, current_owner};

/// Set only by the tests that start a helper, so a plain `--ignored` run does nothing.
const HELPER_VAR: &str = "NIKA_CHANNEL_HELPER";
/// The line a helper prints once it is connected, or listening.
const READY: &str = "channel-helper-ready";

/// The current user.
fn me() -> Owner {
    current_owner().unwrap()
}

/// A test's own place to listen: a folder of its own, and an endpoint inside it (Unix) or a
/// pipe name that is unique to the test (Windows).
struct Place {
    _tmp: TempDir,
    endpoint: Endpoint,
}

impl Place {
    fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        #[cfg(unix)]
        let endpoint = {
            let run = tmp.path().join("run");
            ensure_private_dir(&run, &me()).unwrap();
            let path = run.join("host.sock");
            // Ruling E: a test never listens outside its own folder.
            assert!(path.starts_with(tmp.path()));
            Endpoint::Unix(path)
        };
        #[cfg(windows)]
        let endpoint = Endpoint::Pipe(windows::test_pipe_name());
        Self {
            _tmp: tmp,
            endpoint,
        }
    }

    /// The socket path (Unix only).
    #[cfg(unix)]
    fn socket(&self) -> &std::path::Path {
        match &self.endpoint {
            Endpoint::Unix(path) => path,
            Endpoint::Pipe(_) => unreachable!("a Unix place holds a socket"),
        }
    }
}

/// Binds `place`, connects a client and accepts it.
fn connected(place: &Place) -> (Listener, Conn, Accepted) {
    let listener = Listener::bind(&place.endpoint).unwrap();
    let client = Conn::connect(&place.endpoint).unwrap();
    let accepted = listener.accept().unwrap();
    (listener, client, accepted)
}

/// The text of an endpoint, as the helper reads it back.
fn endpoint_line(endpoint: &Endpoint) -> &str {
    match endpoint {
        Endpoint::Unix(path) => path.to_str().unwrap(),
        Endpoint::Pipe(name) => name,
    }
}

/// The endpoint a line of text names, on this OS.
fn endpoint_of_line(line: &str) -> Endpoint {
    #[cfg(unix)]
    {
        Endpoint::Unix(PathBuf::from(line))
    }
    #[cfg(windows)]
    {
        Endpoint::Pipe(line.to_owned())
    }
}

/// Reads the endpoint from the first line of stdin, as both helpers start.
fn helper_endpoint() -> Endpoint {
    let mut line = String::new();
    io::stdin().read_line(&mut line).unwrap();
    endpoint_of_line(line.trim_end())
}

/// Tells the parent that the helper is ready.
fn say_ready() {
    let mut out = io::stdout();
    writeln!(out, "{READY}").unwrap();
    out.flush().unwrap();
}

/// Blocks until the parent closes its end of the stdin pipe.
fn wait_for_stdin_to_close() {
    let _ = io::copy(&mut io::stdin(), &mut io::sink());
}

/// The helper child that connects to the endpoint it is given and holds the connection.
#[test]
#[ignore = "helper process of the channel tests, started by them with NIKA_CHANNEL_HELPER set"]
fn helper_connects_and_waits_for_stdin_to_close() {
    if std::env::var_os(HELPER_VAR).is_none() {
        return;
    }
    let conn = Conn::connect(&helper_endpoint()).unwrap();
    say_ready();
    wait_for_stdin_to_close();
    drop(conn);
}

/// The helper child that listens at the endpoint it is given, accepts one client and holds the
/// connection.
#[test]
#[ignore = "helper process of the channel tests, started by them with NIKA_CHANNEL_HELPER set"]
fn helper_listens_and_waits_for_stdin_to_close() {
    if std::env::var_os(HELPER_VAR).is_none() {
        return;
    }
    let listener = Listener::bind(&helper_endpoint()).unwrap();
    say_ready();
    let accepted = listener.accept().unwrap();
    wait_for_stdin_to_close();
    drop(accepted);
}

/// A helper child. Dropping it closes its stdin and waits for it, so no failure leaves one behind.
struct Helper {
    child: Child,
    stdin: Option<ChildStdin>,
    /// Kept open so the child never writes into a closed pipe.
    _stdout: BufReader<ChildStdout>,
}

impl Helper {
    /// Starts the helper that connects (`listens` false) or listens (`listens` true) at
    /// `endpoint`, and returns once it has printed its ready line.
    fn start(listens: bool, endpoint: &Endpoint) -> Self {
        let exe = std::env::current_exe().unwrap();
        // `nika_platform::channel::tests` becomes `channel::tests`, the name libtest knows.
        let (_, module) = module_path!().split_once("::").unwrap();
        let test = if listens {
            "helper_listens_and_waits_for_stdin_to_close"
        } else {
            "helper_connects_and_waits_for_stdin_to_close"
        };
        let mut command = Command::new(exe);
        command
            .args([
                "--ignored",
                "--exact",
                &format!("{module}::{test}"),
                "--nocapture",
            ])
            .env_clear()
            .env(HELPER_VAR, "1");
        // A Windows process started with no environment at all may fail to load its libraries.
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{}", endpoint_line(endpoint)).unwrap();
        stdin.flush().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        // libtest prints its own lines first; the ready line comes from the test body.
        let mut seen = String::new();
        loop {
            let mut line = String::new();
            let read = stdout.read_line(&mut line).unwrap();
            assert!(
                read > 0,
                "the helper ended before it was ready; its output: {seen:?}"
            );
            if line.trim_end() == READY {
                break;
            }
            seen.push_str(&line);
        }
        Self {
            child,
            stdin: Some(stdin),
            _stdout: stdout,
        }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stdin = None;
        let _ = self.child.wait();
    }
}

#[test]
fn pos_bind_accept_roundtrip_and_socket_is_0600() {
    let place = Place::new();
    let (_listener, mut client, mut accepted) = connected(&place);
    client.write_all(b"ping").unwrap();
    let mut got = [0_u8; 4];
    accepted.conn.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"ping");
    accepted.conn.write_all(b"pong").unwrap();
    client.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"pong");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = std::fs::metadata(place.socket())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn pos_peer_pid_is_the_connecting_process() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    // This process connects.
    let _client = Conn::connect(&place.endpoint).unwrap();
    let accepted = listener.accept().unwrap();
    assert_eq!(accepted.peer.pid, std::process::id());
    assert_eq!(accepted.peer.owner, me());
    // A child process connects: the pid is the child's, not ours.
    let helper = Helper::start(false, &place.endpoint);
    let accepted = listener.accept().unwrap();
    assert_ne!(helper.pid(), std::process::id());
    assert_eq!(accepted.peer.pid, helper.pid());
    assert_eq!(accepted.peer.owner, me());
}

#[test]
fn pos_accept_time_is_read_on_the_start_clock() {
    let place = Place::new();
    let before = clock_now();
    let (_listener, _client, accepted) = connected(&place);
    let after = clock_now();
    let at = accepted.at;
    assert!(before <= at && at <= after, "{before:?} {at:?} {after:?}");
    // The client is this process: on that clock it started before it was accepted.
    assert!(start_time(std::process::id()).unwrap() <= at);
    // The handle opened at the accept answers for the client's job membership.
    #[cfg(windows)]
    {
        let job = JobHandle::create().unwrap();
        assert!(!job.contains(accepted.pin.process()).unwrap());
    }
}

#[test]
fn pos_server_peer_is_the_listening_process() {
    let place = Place::new();
    let (_listener, client, _accepted) = connected(&place);
    let server = client.server_peer().unwrap();
    assert_eq!(server.pid, std::process::id());
    assert_eq!(server.owner, me());
    // A child process listens: the pid is the child's, not ours.
    let place = Place::new();
    let helper = Helper::start(true, &place.endpoint);
    let client = Conn::connect(&place.endpoint).unwrap();
    let server = client.server_peer().unwrap();
    assert_ne!(helper.pid(), std::process::id());
    assert_eq!(server.pid, helper.pid());
    assert_eq!(server.owner, me());
}

#[test]
fn neg_new_fs_errors_map_to_channel_errors() {
    assert_eq!(
        ChannelError::from(FsError::BadName),
        ChannelError::Io(io::ErrorKind::InvalidInput)
    );
    assert_eq!(
        ChannelError::from(FsError::Escaped),
        ChannelError::NotASocketPath
    );
    assert_eq!(
        ChannelError::from(FsError::LooseMode),
        ChannelError::NotASocketPath
    );
}

#[cfg(unix)]
#[test]
fn pos_stale_entries_at_socket_path_are_replaced() {
    use std::fs;
    use std::os::unix::fs::{FileTypeExt, symlink};

    let place = Place::new();
    let path = place.socket();
    let run = path.parent().unwrap();

    // A dead socket file: its listener is gone, the file stays.
    drop(Listener::bind(&place.endpoint).unwrap());
    assert!(fs::symlink_metadata(path).unwrap().file_type().is_socket());
    let (listener, _client, accepted) = connected(&place);
    assert_eq!(accepted.peer.pid, std::process::id());
    drop(listener);

    // A regular file.
    fs::remove_file(path).unwrap();
    fs::write(path, b"not a socket").unwrap();
    let listener = Listener::bind(&place.endpoint).unwrap();
    assert!(fs::symlink_metadata(path).unwrap().file_type().is_socket());
    drop(listener);

    // A link to a file: the link goes, what it points to stays.
    fs::remove_file(path).unwrap();
    let target = run.join("target.txt");
    fs::write(&target, b"keep me").unwrap();
    symlink(&target, path).unwrap();
    let listener = Listener::bind(&place.endpoint).unwrap();
    assert!(fs::symlink_metadata(path).unwrap().file_type().is_socket());
    assert_eq!(fs::read(&target).unwrap(), b"keep me");
    drop(listener);

    // A link that leads nowhere.
    fs::remove_file(path).unwrap();
    symlink(run.join("missing"), path).unwrap();
    let listener = Listener::bind(&place.endpoint).unwrap();
    assert!(fs::symlink_metadata(path).unwrap().file_type().is_socket());
    assert!(!run.join("missing").exists());
    drop(listener);
}

#[cfg(unix)]
#[test]
fn neg_folder_at_socket_path_refuses() {
    use std::fs;

    let place = Place::new();
    let path = place.socket();
    fs::create_dir(path).unwrap();
    fs::write(path.join("inner"), b"keep me").unwrap();
    assert!(matches!(
        Listener::bind(&place.endpoint),
        Err(ChannelError::NotASocketPath)
    ));
    // Nothing was removed.
    assert!(path.is_dir());
    assert_eq!(fs::read(path.join("inner")).unwrap(), b"keep me");
}

#[cfg(unix)]
#[test]
fn neg_fifo_at_socket_path_refuses() {
    use std::ffi::CString;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::FileTypeExt;

    #[allow(
        unsafe_code,
        reason = "std has no call that makes a FIFO, and this test needs one at the socket path"
    )]
    fn mkfifo(path: &std::path::Path) {
        let c_path = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: `c_path` is a NUL-terminated string that outlives the call.
        let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
        assert_eq!(rc, 0, "{}", io::Error::last_os_error());
    }

    let place = Place::new();
    mkfifo(place.socket());
    assert!(matches!(
        Listener::bind(&place.endpoint),
        Err(ChannelError::NotASocketPath)
    ));
    assert!(
        fs::symlink_metadata(place.socket())
            .unwrap()
            .file_type()
            .is_fifo()
    );
}

#[cfg(unix)]
#[test]
fn neg_bind_does_not_create_the_folder() {
    let tmp = TempDir::new().unwrap();
    let folder = tmp.path().join("missing");
    let endpoint = Endpoint::Unix(folder.join("host.sock"));
    assert_eq!(
        Listener::bind(&endpoint).unwrap_err(),
        ChannelError::Io(io::ErrorKind::NotFound)
    );
    assert!(!folder.exists());
}

#[cfg(unix)]
#[test]
fn pos_local_identity_names_the_socket_file() {
    use crate::private_fs::file_identity;

    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    assert_eq!(
        listener.local_identity(),
        Some(file_identity(place.socket()).unwrap())
    );
}

#[cfg(unix)]
#[test]
fn neg_a_client_that_left_before_accept_never_stops_the_listener() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    drop(Conn::connect(&place.endpoint).unwrap());
    // Whether the OS still tells who the departed client was is its own business; what counts is
    // that the answer is a value and not a panic, and that the listener goes on.
    let first = listener.accept();
    assert!(
        matches!(first, Ok(_) | Err(ChannelError::Peer(_))),
        "{first:?}"
    );
    let _client = Conn::connect(&place.endpoint).unwrap();
    let second = listener.accept().unwrap();
    assert_eq!(second.peer.pid, std::process::id());
}

#[test]
fn pos_read_timeout_ends_a_silent_read() {
    let place = Place::new();
    let (_listener, client, mut accepted) = connected(&place);
    accepted
        .conn
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let started = Instant::now();
    let mut buf = [0_u8; 1];
    let e = accepted.conn.read(&mut buf).unwrap_err();
    let waited = started.elapsed();
    assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    assert!(waited >= Duration::from_millis(150), "{waited:?}");
    assert!(waited < Duration::from_secs(5), "{waited:?}");
    drop(client);
}

#[test]
fn pos_a_clone_shares_the_read_timeout() {
    let place = Place::new();
    let (_listener, client, accepted) = connected(&place);
    let mut reader = accepted.conn.try_clone().unwrap();
    // Set on the original after the clone was made: the clone sees it.
    accepted
        .conn
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let mut buf = [0_u8; 1];
    let e = reader.read(&mut buf).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    drop(client);
}

#[test]
fn neg_a_zero_read_timeout_is_refused() {
    let place = Place::new();
    let (_listener, client, _accepted) = connected(&place);
    let e = client.set_read_timeout(Some(Duration::ZERO)).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
}

/// Writes to `conn`, whose peer reads nothing, until a write fails, on a thread of its own so
/// that a write with no limit fails the test and does not hang it. At most 64 MiB, far more than
/// any buffer of a socket or a pipe holds.
fn fill_until_error(mut conn: Conn) -> io::Error {
    let (done, failed) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let chunk = vec![0_u8; 64 * 1024];
        for _ in 0..1024 {
            if let Err(e) = conn.write_all(&chunk) {
                let _ = done.send(e);
                return;
            }
        }
    });
    failed
        .recv_timeout(Duration::from_secs(20))
        .expect("the write neither ended nor failed")
}

#[test]
fn neg_a_write_to_a_peer_that_never_reads_times_out() {
    let place = Place::new();
    let (_listener, client, accepted) = connected(&place);
    let server = accepted.conn;
    // Set on a clone: the original shares it.
    server
        .try_clone()
        .unwrap()
        .set_write_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let started = Instant::now();
    let e = fill_until_error(server);
    assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    assert!(started.elapsed() >= Duration::from_millis(150));
    drop(client);
}

#[test]
fn neg_a_zero_write_timeout_is_refused() {
    let place = Place::new();
    let (_listener, client, _accepted) = connected(&place);
    let e = client.set_write_timeout(Some(Duration::ZERO)).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn pos_a_clone_reads_while_the_original_writes() {
    let place = Place::new();
    let (_listener, mut client, accepted) = connected(&place);
    let mut server = accepted.conn;
    let mut server_reader = server.try_clone().unwrap();
    // A generous timeout, so a regression fails the test and does not hang it.
    server_reader
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let reader = std::thread::spawn(move || {
        let mut got = [0_u8; 5];
        server_reader.read_exact(&mut got).map(|()| got)
    });
    // The original writes while the clone is blocked in its read.
    server.write_all(b"hello").unwrap();
    let mut got = [0_u8; 5];
    client.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"hello");
    // Now the client answers, and the clone's read ends.
    client.write_all(b"reply").unwrap();
    assert_eq!(&reader.join().unwrap().unwrap(), b"reply");
}

/// The longest any wait of the shutdown tests takes.
const BOUND: Duration = Duration::from_secs(5);

/// How long a call has to stay silent to count as one that waits.
const WAITS: Duration = Duration::from_millis(200);

/// Runs `call` on a thread of its own and gives what it returned, within [`BOUND`].
fn bounded<T: Send + 'static>(call: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(call());
    });
    result.recv_timeout(BOUND).expect("the call did not end")
}

/// Both ends of a connection: the server's, then the client's.
fn both_ends(place: &Place) -> (Listener, Conn, Conn) {
    let (listener, client, accepted) = connected(place);
    (listener, accepted.conn, client)
}

#[test]
fn pos_a_clone_writes_while_the_original_waits_in_a_read() {
    let place = Place::new();
    let (_listener, mut server, mut client) = both_ends(&place);
    let mut writer = server.try_clone().unwrap();
    let (done, read) = mpsc::channel();
    std::thread::spawn(move || {
        let mut got = [0_u8; 1];
        let _ = done.send(server.read_exact(&mut got).map(|()| got));
    });
    assert!(read.recv_timeout(WAITS).is_err(), "the read did not wait");

    // The client gets this before it writes anything.
    bounded(move || writer.write_all(b"x")).unwrap();
    let (got, mut client) = bounded(move || {
        let mut got = [0_u8; 1];
        client.read_exact(&mut got).unwrap();
        (got, client)
    });
    assert_eq!(&got, b"x");
    client.write_all(b"y").unwrap();
    assert_eq!(&read.recv_timeout(BOUND).unwrap().unwrap(), b"y");
}

#[test]
fn pos_shutdown_ends_a_read_that_waits_in_another_thread() {
    for server_side in [true, false] {
        let place = Place::new();
        let (_listener, server, client) = both_ends(&place);
        let (end, _peer) = if server_side {
            (server, client)
        } else {
            (client, server)
        };
        let mut reader = end.try_clone().unwrap();
        let (done, read) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(reader.read(&mut [0_u8; 1]));
        });
        assert!(read.recv_timeout(WAITS).is_err(), "the read did not wait");

        end.shutdown().unwrap();

        let got = read.recv_timeout(BOUND).expect("the read did not end");
        assert!(matches!(got, Ok(0) | Err(_)), "{server_side}: {got:?}");
    }
}

#[test]
fn pos_shutdown_ends_a_write_that_waits_in_another_thread() {
    // With no limit, and with one far longer than the test.
    for limit in [None, Some(Duration::from_secs(60))] {
        for server_side in [true, false] {
            let place = Place::new();
            let (_listener, server, client) = both_ends(&place);
            let (end, _peer) = if server_side {
                (server, client)
            } else {
                (client, server)
            };
            end.set_write_timeout(limit).unwrap();
            let mut writer = end.try_clone().unwrap();
            let (wrote, written) = mpsc::channel();
            std::thread::spawn(move || {
                let chunk = vec![0_u8; 64 * 1024];
                loop {
                    let result = writer.write_all(&chunk);
                    let ended = result.is_err();
                    if wrote.send(result).is_err() || ended {
                        return;
                    }
                }
            });
            // The peer reads nothing: its buffer is full once a write stays unanswered.
            let mut chunks = 0;
            while let Ok(result) = written.recv_timeout(WAITS) {
                result.unwrap();
                chunks += 1;
                assert!(chunks < 1024, "the writes never waited");
            }

            end.shutdown().unwrap();

            // Writes that ended before the shutdown may still be on their way; the first that
            // fails ends the writer.
            let deadline = Instant::now() + BOUND;
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                let got = written.recv_timeout(left);
                if got.expect("the write did not end").is_err() {
                    break;
                }
            }
        }
    }
}

#[test]
fn neg_the_peer_reads_the_end_after_a_shutdown() {
    // On Windows a client's shutdown ends its own calls only: the server is told when the
    // client's last handle closes.
    let sides: &[bool] = if cfg!(windows) {
        &[true]
    } else {
        &[true, false]
    };
    for &server_side in sides {
        let place = Place::new();
        let (_listener, server, client) = both_ends(&place);
        let (end, mut peer) = if server_side {
            (server, client)
        } else {
            (client, server)
        };
        let _clone = end.try_clone().unwrap();

        end.shutdown().unwrap();

        let got = bounded(move || peer.read(&mut [0_u8; 1]));
        assert!(matches!(got, Ok(0)), "{server_side}: {got:?}");
    }
}

#[test]
fn neg_a_call_after_a_shutdown_fails_on_every_clone() {
    for server_side in [true, false] {
        let place = Place::new();
        let (_listener, server, client) = both_ends(&place);
        let (end, _peer) = if server_side {
            (server, client)
        } else {
            (client, server)
        };
        let clone = end.try_clone().unwrap();

        end.shutdown().unwrap();
        // A second time is not an error.
        clone.shutdown().unwrap();

        let late = end.try_clone().unwrap();
        for mut conn in [end, clone, late] {
            let (read, write) = bounded(move || {
                let read = conn.read(&mut [0_u8; 1]);
                (read, conn.write(b"x"))
            });
            let not_connected = io::ErrorKind::NotConnected;
            assert_eq!(read.unwrap_err().kind(), not_connected, "{server_side}");
            assert_eq!(write.unwrap_err().kind(), not_connected, "{server_side}");
        }
    }
}

#[test]
fn pos_what_the_server_wrote_is_read_after_it_closed() {
    let place = Place::new();
    let (_listener, mut client, accepted) = connected(&place);
    let mut server = accepted.conn;
    // A generous timeout, set while the server is still there: macOS refuses to set a socket's
    // timeout (EINVAL) once the peer has closed it.
    client
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    server.write_all(b"last words").unwrap();
    drop(server);
    let mut all = Vec::new();
    client.read_to_end(&mut all).unwrap();
    assert_eq!(all, b"last words");
}

#[test]
fn neg_connect_with_no_listener_is_not_running() {
    let place = Place::new();
    assert_eq!(
        Conn::connect(&place.endpoint).unwrap_err(),
        ChannelError::NotRunning
    );
    // A dead socket file is the same: the file is there and nobody answers.
    #[cfg(unix)]
    {
        drop(Listener::bind(&place.endpoint).unwrap());
        assert!(place.socket().exists());
        assert_eq!(
            Conn::connect(&place.endpoint).unwrap_err(),
            ChannelError::NotRunning
        );
    }
}

#[test]
fn neg_wrong_endpoint_kind_is_unsupported() {
    #[cfg(unix)]
    let other = Endpoint::Pipe(r"\\.\pipe\nika-test-0000000000000000".to_owned());
    #[cfg(windows)]
    let other = Endpoint::Unix(PathBuf::from("host.sock"));
    assert!(matches!(
        Listener::bind(&other),
        Err(ChannelError::Unsupported)
    ));
    assert!(matches!(
        Conn::connect(&other),
        Err(ChannelError::Unsupported)
    ));
}

#[test]
fn pos_a_connection_can_move_to_another_thread() {
    fn assert_send<T: Send>() {}
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send::<Conn>();
    assert_send_sync::<Listener>();
}

#[test]
fn pos_suffixed_pipe_name_is_the_base_a_dash_and_16_lowercase_hex() {
    let base = r"\\.\pipe\nika-df1d666f767c7d51";
    let name = suffixed_pipe_name(base, [0x00, 0x01, 0x0a, 0xff, 0x10, 0x20, 0xab, 0xcd]);
    assert_eq!(name, format!("{base}-00010aff1020abcd"));
    // What the writer makes, the reader accepts.
    assert_eq!(pipe_name_from_file(base, name.as_bytes()), Some(name));
}

#[test]
fn neg_pipe_name_bytes_are_accepted_only_when_exact() {
    let base = r"\\.\pipe\nika-df1d666f767c7d51";
    let good = format!("{base}-0123456789abcdef");
    assert_eq!(
        pipe_name_from_file(base, good.as_bytes()).as_deref(),
        Some(good.as_str())
    );
    let refused: Vec<Vec<u8>> = vec![
        // Another pipe, the base alone, the base and a dash alone.
        br"\\.\pipe\other".to_vec(),
        base.as_bytes().to_vec(),
        format!("{base}-").into_bytes(),
        // A suffix that is not 16 lowercase hex digits.
        format!("{base}-xyz").into_bytes(),
        format!("{base}-0123456789abcde").into_bytes(),
        format!("{base}-0123456789abcdef0").into_bytes(),
        format!("{base}-0123456789ABCDEF").into_bytes(),
        format!("{base}-0123456789abcdeg").into_bytes(),
        // Another separator, a newline, a space: no trimming.
        format!("{base}_0123456789abcdef").into_bytes(),
        format!("{good}\n").into_bytes(),
        format!("{good} ").into_bytes(),
        format!(" {good}").into_bytes(),
        // Another base that merely starts like this one, and a different case.
        format!("{base}0-0123456789abcdef").into_bytes(),
        good.to_uppercase().into_bytes(),
        // Too long, and empty.
        vec![b'a'; 200],
        Vec::new(),
    ];
    for bytes in refused {
        assert_eq!(
            pipe_name_from_file(base, &bytes),
            None,
            "{:?}",
            String::from_utf8_lossy(&bytes)
        );
    }
}

#[test]
fn pos_wait_millis_rounds_up_and_means_neither_zero_nor_for_ever() {
    assert_eq!(wait_millis(Duration::from_millis(200)), 200);
    assert_eq!(wait_millis(Duration::from_micros(1500)), 2);
    assert_eq!(wait_millis(Duration::from_secs(2)), 2000);
}

#[test]
fn neg_wait_millis_clamps_the_ends() {
    // Below one millisecond a wait is still a wait: 0 would mean "do not wait" or "the default".
    assert_eq!(wait_millis(Duration::from_nanos(1)), 1);
    assert_eq!(wait_millis(Duration::ZERO), 1);
    // `INFINITE` is `u32::MAX`; a long timeout stays below it.
    assert_eq!(wait_millis(Duration::MAX), u32::MAX - 1);
    assert_eq!(
        wait_millis(Duration::from_millis(u64::from(u32::MAX))),
        u32::MAX - 1
    );
}

/// A private run folder that holds `held` as `pipe.name`, and the folder's owner.
fn run_with_pipe_name(held: &[u8]) -> (TempDir, PathBuf, Owner) {
    let tmp = TempDir::new().unwrap();
    let run = tmp.path().join("run");
    let owner = current_owner().unwrap();
    ensure_private_dir(&run, &owner).unwrap();
    write_private_atomic(&run, "pipe.name", held, &owner).unwrap();
    (tmp, run, owner)
}

#[test]
fn pos_forget_pipe_name_removes_the_record_of_that_name() {
    let (_tmp, run, owner) = run_with_pipe_name(b"pipe-a");
    forget_pipe_name(&run, "pipe-a", &owner);
    assert!(!run.join("pipe.name").exists());
    // Nothing to remove is not an error.
    forget_pipe_name(&run, "pipe-a", &owner);
}

#[test]
fn neg_forget_pipe_name_keeps_the_record_of_another_name() {
    // A newer host has written its own name, or one that only starts like this host's.
    for held in [&b"pipe-b"[..], b"pipe-a0", b"pipe-a\n", b""] {
        let (_tmp, run, owner) = run_with_pipe_name(held);
        forget_pipe_name(&run, "pipe-a", &owner);
        assert_eq!(std::fs::read(run.join("pipe.name")).unwrap(), held);
    }
}

#[test]
fn neg_channel_errors_say_what_happened() {
    let words = [
        ChannelError::NotASocketPath,
        ChannelError::NotRunning,
        ChannelError::Unsupported,
        ChannelError::Peer(io::ErrorKind::PermissionDenied),
        ChannelError::Io(io::ErrorKind::PermissionDenied),
    ]
    .map(|e| e.to_string());
    for (i, a) in words.iter().enumerate() {
        assert_ne!(a.as_str(), "", "an error with no words");
        for b in &words[i + 1..] {
            assert_ne!(a, b);
        }
    }
}
