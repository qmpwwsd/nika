//! Tests of the checked connect. They run on the OS they are built for: macOS locally, Linux and
//! Windows in CI. The verdict functions are pure and run everywhere.
//!
//! The listener is always this test process, on a socket in a private folder inside the test's own
//! `TempDir` (or a pipe named `\\.\pipe\nika-test-<16 hex>`), so no test touches nika's real
//! folders or its real pipe name. No test sleeps for timing; the waits that remain are bounds
//! the code under test is told to keep (`connect_or_start`'s `wait`), asserted from below only.

use std::cell::{Cell, RefCell};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{
    ConnectError, FakeServerCheck, ServerCheck, ServerCheckError, SiblingExeCheck, check_server,
    connect_checked, connect_or_start, exe_verdict, live_host,
};
use crate::channel::{ChannelError, Conn, Endpoint, Listener, ServerPeer};
#[cfg(unix)]
use crate::private_fs::ensure_private_dir;
use crate::procinfo::{ProcError, ProcStart, own_exe_realpath, start_time};
#[cfg(windows)]
use crate::rand::random_bytes;
use crate::testing::TempDir;
use crate::user::{Owner, current_owner};

/// The current user.
fn me() -> Owner {
    current_owner().unwrap()
}

/// A user other than the current one.
fn other_owner() -> Owner {
    #[cfg(unix)]
    {
        let Owner::Uid(uid) = me() else {
            unreachable!("a Unix owner is a user id")
        };
        Owner::Uid(uid.wrapping_add(1))
    }
    #[cfg(windows)]
    {
        Owner::Sid("S-1-5-21-1111111111-1111111111-1111111111-1001".to_owned())
    }
}

/// The peer a check is asked about: this user, the process `pid`.
fn peer(pid: u32) -> ServerPeer {
    ServerPeer { pid, owner: me() }
}

/// A fake check that lets this very process through: the listener of every test.
fn allow_this_process() -> FakeServerCheck {
    FakeServerCheck {
        allowed: vec![std::process::id()],
    }
}

/// A test's own place to listen: a private folder of its own and a socket inside it (Unix), or a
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
        let endpoint = Endpoint::Pipe(format!(
            r"\\.\pipe\nika-test-{:016x}",
            u64::from_be_bytes(random_bytes::<8>().unwrap())
        ));
        Self {
            _tmp: tmp,
            endpoint,
        }
    }

    /// The socket path (Unix only).
    #[cfg(unix)]
    fn socket(&self) -> &Path {
        match &self.endpoint {
            Endpoint::Unix(path) => path,
            Endpoint::Pipe(_) => unreachable!("a Unix place holds a socket"),
        }
    }
}

/// A check that accepts every peer and counts how often it was asked.
#[derive(Default)]
struct Recorder {
    asked: AtomicUsize,
}

impl Recorder {
    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl ServerCheck for Recorder {
    fn check_peer(&self, _peer: &ServerPeer) -> Result<(), ServerCheckError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn is_live_host(&self, _pid: u32, _start: ProcStart) -> Result<bool, ServerCheckError> {
        Ok(true)
    }
}

/// Holds the verdict of `inner` back until the listener side holds the connection and has set its
/// read timeout. Without it the refusal could close the connection first: macOS refuses to set a
/// timeout on a socket whose peer has closed, and a closed pipe has no peer to read on Windows.
struct Gated<'a> {
    accepted: mpsc::Receiver<()>,
    inner: &'a dyn ServerCheck,
}

impl ServerCheck for Gated<'_> {
    fn check_peer(&self, peer: &ServerPeer) -> Result<(), ServerCheckError> {
        // A listener that never signs is a failed test, found by the read below, not a hang here.
        let _ = self.accepted.recv_timeout(Duration::from_secs(20));
        self.inner.check_peer(peer)
    }

    fn is_live_host(&self, pid: u32, start: ProcStart) -> Result<bool, ServerCheckError> {
        self.inner.is_live_host(pid, start)
    }
}

#[test]
fn pos_fake_check_lets_a_listed_pid_through() {
    let fake = FakeServerCheck {
        allowed: vec![7, 9],
    };
    assert_eq!(fake.check_peer(&peer(7)), Ok(()));
    assert_eq!(fake.check_peer(&peer(9)), Ok(()));
    assert_eq!(fake.is_live_host(7, ProcStart(1)), Ok(true));
}

#[test]
fn neg_fake_check_refuses_an_unlisted_pid() {
    let fake = FakeServerCheck {
        allowed: vec![7, 9],
    };
    assert_eq!(
        fake.check_peer(&peer(8)),
        Err(ServerCheckError::NotNika { exe: None })
    );
    assert_eq!(fake.is_live_host(8, ProcStart(1)), Ok(false));
    assert_eq!(
        FakeServerCheck::default().check_peer(&peer(7)),
        Err(ServerCheckError::NotNika { exe: None })
    );
}

#[test]
fn neg_fake_listener_gets_zero_bytes() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let (accepted_tx, accepted_rx) = mpsc::channel();
    // The listener side: accepts, then reads until the client closes. A generous timeout, set
    // while the client is still there, so a regression fails the test and does not hang it.
    let reader = thread::spawn(move || {
        let mut accepted = listener.accept().unwrap();
        accepted
            .conn
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        accepted_tx.send(()).unwrap();
        let mut all = Vec::new();
        accepted.conn.read_to_end(&mut all).map(|_| all)
    });
    let nobody = FakeServerCheck { allowed: vec![] };
    let check = Gated {
        accepted: accepted_rx,
        inner: &nobody,
    };
    let refused = connect_checked(&place.endpoint, &me(), &check).unwrap_err();
    assert_eq!(
        refused,
        ConnectError::NotNika(ServerCheckError::NotNika { exe: None })
    );
    // The client dropped the connection, and wrote nothing into it before.
    let got = reader.join().unwrap().unwrap();
    assert!(got.is_empty(), "the listener read {got:?}");
}

#[test]
fn pos_sibling_exe_check_accepts_its_own_binary() {
    let place = Place::new();
    let _listener = Listener::bind(&place.endpoint).unwrap();
    // The listener is this process, so the program at the other end is this test binary.
    let check = SiblingExeCheck::new(own_exe_realpath().unwrap());
    let conn = connect_checked(&place.endpoint, &me(), &check).unwrap();
    drop(conn);
}

#[test]
fn neg_sibling_exe_check_refuses_another_binary() {
    let place = Place::new();
    let _listener = Listener::bind(&place.endpoint).unwrap();
    let tmp = TempDir::new().unwrap();
    let other = tmp.path().join("another-program");
    let check = SiblingExeCheck::new(other);
    let refused = connect_checked(&place.endpoint, &me(), &check).unwrap_err();
    assert_eq!(
        refused,
        ConnectError::NotNika(ServerCheckError::NotNika {
            exe: Some(own_exe_realpath().unwrap())
        })
    );
}

#[test]
fn neg_sibling_exe_check_of_a_gone_process_is_unreadable() {
    let check = SiblingExeCheck::new(own_exe_realpath().unwrap());
    assert_eq!(
        check.check_peer(&peer(u32::MAX)),
        Err(ServerCheckError::Unreadable)
    );
    assert_eq!(
        check.check_peer(&peer(0)),
        Err(ServerCheckError::Unreadable)
    );
}

#[test]
fn pos_exe_verdict_passes_only_the_expected_program() {
    let expected = PathBuf::from("expected-program");
    assert_eq!(exe_verdict(Ok(expected.clone()), &expected), Ok(()));
}

#[test]
fn neg_exe_verdict_names_another_program() {
    let expected = PathBuf::from("expected-program");
    let other = PathBuf::from("other-program");
    assert_eq!(
        exe_verdict(Ok(other.clone()), &expected),
        Err(ServerCheckError::NotNika { exe: Some(other) })
    );
}

#[test]
fn neg_exe_verdict_unreadable_is_never_a_pass() {
    let expected = PathBuf::from("expected-program");
    for error in [ProcError::Gone, ProcError::Denied, ProcError::Unreadable] {
        assert_eq!(
            exe_verdict(Err(error), &expected),
            Err(ServerCheckError::Unreadable),
            "{error:?}"
        );
    }
}

#[test]
fn pos_live_host_is_this_process_when_start_and_program_match() {
    let me_pid = std::process::id();
    let check = SiblingExeCheck::new(own_exe_realpath().unwrap());
    let start = start_time(me_pid).unwrap();
    assert_eq!(check.is_live_host(me_pid, start), Ok(true));
}

#[test]
fn neg_live_host_with_another_start_is_not_live() {
    let me_pid = std::process::id();
    let check = SiblingExeCheck::new(own_exe_realpath().unwrap());
    let start = start_time(me_pid).unwrap();
    // The pid is the same and the process is another one: the id was reused.
    assert_eq!(
        check.is_live_host(me_pid, ProcStart(start.0.wrapping_add(1))),
        Ok(false)
    );
}

#[test]
fn neg_live_host_that_is_gone_is_not_live() {
    let check = SiblingExeCheck::new(own_exe_realpath().unwrap());
    assert_eq!(check.is_live_host(u32::MAX, ProcStart(1)), Ok(false));
}

#[test]
fn neg_live_host_running_another_program_is_not_live() {
    let me_pid = std::process::id();
    let tmp = TempDir::new().unwrap();
    let check = SiblingExeCheck::new(tmp.path().join("another-program"));
    let start = start_time(me_pid).unwrap();
    assert_eq!(check.is_live_host(me_pid, start), Ok(false));
}

#[test]
fn pos_live_host_verdict_follows_start_then_program() {
    let expected = PathBuf::from("expected-program");
    let start = ProcStart(40);
    let live = live_host(&expected, 5, start, |_| Ok(start), |_| Ok(expected.clone()));
    assert_eq!(live, Ok(true));
}

#[test]
fn neg_live_host_verdict_gone_and_other_facts_are_false() {
    let expected = PathBuf::from("expected-program");
    let start = ProcStart(40);
    let program_read = Cell::new(false);
    let exe_of = |_| {
        program_read.set(true);
        Ok(expected.clone())
    };
    // The process is gone, or started at another time: not the host, and its program is not read.
    assert_eq!(
        live_host(&expected, 5, start, |_| Err(ProcError::Gone), exe_of),
        Ok(false)
    );
    assert_eq!(
        live_host(&expected, 5, start, |_| Ok(ProcStart(41)), exe_of),
        Ok(false)
    );
    assert!(!program_read.get());
    // The same start and a program that is gone, or another one.
    assert_eq!(
        live_host(&expected, 5, start, |_| Ok(start), |_| Err(ProcError::Gone)),
        Ok(false)
    );
    let other = PathBuf::from("other-program");
    assert_eq!(
        live_host(&expected, 5, start, |_| Ok(start), |_| Ok(other.clone())),
        Ok(false)
    );
}

#[test]
fn neg_live_host_verdict_unreadable_facts_are_errors_not_answers() {
    let expected = PathBuf::from("expected-program");
    let start = ProcStart(40);
    for error in [ProcError::Denied, ProcError::Unreadable] {
        assert_eq!(
            live_host(
                &expected,
                5,
                start,
                |_| Err(error),
                |_| Ok(expected.clone())
            ),
            Err(ServerCheckError::Unreadable),
            "start: {error:?}"
        );
        assert_eq!(
            live_host(&expected, 5, start, |_| Ok(start), |_| Err(error)),
            Err(ServerCheckError::Unreadable),
            "program: {error:?}"
        );
    }
}

#[test]
fn pos_connect_checked_returns_a_connection_that_works() {
    let place = Place::new();
    let listener = Listener::bind(&place.endpoint).unwrap();
    let mut conn = connect_checked(&place.endpoint, &me(), &allow_this_process()).unwrap();
    let mut accepted = listener.accept().unwrap();
    conn.write_all(b"ping").unwrap();
    let mut got = [0_u8; 4];
    accepted.conn.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"ping");
}

#[test]
fn neg_connect_checked_with_no_listener_is_not_running() {
    let place = Place::new();
    let check = Recorder::default();
    let refused = connect_checked(&place.endpoint, &me(), &check).unwrap_err();
    // One shape for "nothing listens": never `Channel(NotRunning)`.
    assert_eq!(refused, ConnectError::NotRunning);
    assert_eq!(check.asked(), 0);
}

#[test]
fn neg_connect_checked_to_an_endpoint_of_the_other_os_is_unsupported() {
    #[cfg(unix)]
    let other = Endpoint::Pipe(r"\\.\pipe\nika-test-0000000000000000".to_owned());
    #[cfg(windows)]
    let other = Endpoint::Unix(PathBuf::from("host.sock"));
    let check = Recorder::default();
    assert_eq!(
        connect_checked(&other, &me(), &check).unwrap_err(),
        ConnectError::Channel(ChannelError::Unsupported)
    );
    assert_eq!(check.asked(), 0);
}

#[test]
fn pos_check_server_asks_the_check_once_the_owner_matches() {
    let place = Place::new();
    let _listener = Listener::bind(&place.endpoint).unwrap();
    let conn = Conn::connect(&place.endpoint).unwrap();
    let check = Recorder::default();
    assert_eq!(check_server(&conn, &me(), &check), Ok(()));
    assert_eq!(check.asked(), 1);
}

#[test]
fn neg_server_process_of_another_owner_is_refused_before_the_check() {
    let place = Place::new();
    let _listener = Listener::bind(&place.endpoint).unwrap();
    let conn = Conn::connect(&place.endpoint).unwrap();
    let check = Recorder::default();
    assert_eq!(
        check_server(&conn, &other_owner(), &check),
        Err(ConnectError::NotNika(ServerCheckError::ForeignOwner))
    );
    assert_eq!(check.asked(), 0);
}

#[test]
fn neg_server_of_another_owner_gets_no_connection_and_no_check() {
    let place = Place::new();
    let _listener = Listener::bind(&place.endpoint).unwrap();
    let check = Recorder::default();
    // On Unix the socket file is the first to refuse, on Windows the pipe's server.
    assert_eq!(
        connect_checked(&place.endpoint, &other_owner(), &check).unwrap_err(),
        ConnectError::NotNika(ServerCheckError::ForeignOwner)
    );
    assert_eq!(check.asked(), 0);
}

#[test]
fn pos_connect_or_start_does_not_start_a_host_that_answers() {
    let place = Place::new();
    let _listener = Listener::bind(&place.endpoint).unwrap();
    let started = Cell::new(0_u32);
    let start = || {
        started.set(started.get() + 1);
        Ok(())
    };
    let conn = connect_or_start(
        &place.endpoint,
        &me(),
        &allow_this_process(),
        &start,
        Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(started.get(), 0);
    drop(conn);
}

#[test]
fn pos_connect_or_start_waits_for_a_late_listener() {
    let place = Place::new();
    let started = Cell::new(0_u32);
    let binders: RefCell<Vec<JoinHandle<Listener>>> = RefCell::new(Vec::new());
    let endpoint = place.endpoint.clone();
    // The start returns at once; the host it starts binds 300 ms later, on another thread.
    let start = || {
        started.set(started.get() + 1);
        let endpoint = endpoint.clone();
        binders.borrow_mut().push(thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            Listener::bind(&endpoint).unwrap()
        }));
        Ok(())
    };
    let began = Instant::now();
    let conn = connect_or_start(
        &place.endpoint,
        &me(),
        &allow_this_process(),
        &start,
        Duration::from_secs(20),
    )
    .unwrap();
    assert!(began.elapsed() >= Duration::from_millis(300));
    assert_eq!(started.get(), 1);
    let listener = binders.into_inner().pop().unwrap().join().unwrap();
    let accepted = listener.accept().unwrap();
    assert_eq!(accepted.peer.pid, std::process::id());
    drop(conn);
}

#[test]
fn neg_connect_or_start_gives_up_after_the_wait() {
    let place = Place::new();
    let started = Cell::new(0_u32);
    let start = || {
        started.set(started.get() + 1);
        Ok(())
    };
    let wait = Duration::from_millis(500);
    let began = Instant::now();
    let refused =
        connect_or_start(&place.endpoint, &me(), &allow_this_process(), &start, wait).unwrap_err();
    assert_eq!(refused, ConnectError::NotRunning);
    assert_eq!(started.get(), 1);
    assert!(began.elapsed() >= wait, "{:?}", began.elapsed());
}

#[test]
fn neg_refused_check_never_starts_a_host() {
    let place = Place::new();
    let _listener = Listener::bind(&place.endpoint).unwrap();
    let started = Cell::new(0_u32);
    let start = || {
        started.set(started.get() + 1);
        Ok(())
    };
    let nobody = FakeServerCheck { allowed: vec![] };
    let refused = connect_or_start(
        &place.endpoint,
        &me(),
        &nobody,
        &start,
        Duration::from_secs(5),
    )
    .unwrap_err();
    assert_eq!(
        refused,
        ConnectError::NotNika(ServerCheckError::NotNika { exe: None })
    );
    assert_eq!(started.get(), 0);
}

#[test]
fn neg_a_late_listener_that_fails_the_check_is_refused_and_not_started_again() {
    let place = Place::new();
    let started = Cell::new(0_u32);
    let binders: RefCell<Vec<JoinHandle<Listener>>> = RefCell::new(Vec::new());
    let endpoint = place.endpoint.clone();
    let start = || {
        started.set(started.get() + 1);
        let endpoint = endpoint.clone();
        binders.borrow_mut().push(thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            Listener::bind(&endpoint).unwrap()
        }));
        Ok(())
    };
    // Every try after the start goes through the checks too: what binds is not the host.
    let nobody = FakeServerCheck { allowed: vec![] };
    let refused = connect_or_start(
        &place.endpoint,
        &me(),
        &nobody,
        &start,
        Duration::from_secs(20),
    )
    .unwrap_err();
    assert_eq!(
        refused,
        ConnectError::NotNika(ServerCheckError::NotNika { exe: None })
    );
    assert_eq!(started.get(), 1);
    // Keeps the listener alive until here, and joins the thread.
    drop(binders.into_inner().pop().unwrap().join().unwrap());
}

#[test]
fn neg_other_errors_never_start_a_host() {
    #[cfg(unix)]
    let other = Endpoint::Pipe(r"\\.\pipe\nika-test-0000000000000000".to_owned());
    #[cfg(windows)]
    let other = Endpoint::Unix(PathBuf::from("host.sock"));
    let started = Cell::new(0_u32);
    let start = || {
        started.set(started.get() + 1);
        Ok(())
    };
    let refused = connect_or_start(
        &other,
        &me(),
        &allow_this_process(),
        &start,
        Duration::from_secs(5),
    )
    .unwrap_err();
    assert_eq!(refused, ConnectError::Channel(ChannelError::Unsupported));
    assert_eq!(started.get(), 0);
}

#[test]
fn neg_a_failed_start_is_returned_at_once() {
    let place = Place::new();
    let started = Cell::new(0_u32);
    let start = || {
        started.set(started.get() + 1);
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    };
    // A long wait: an error that were retried would end as `NotRunning` after it.
    let refused = connect_or_start(
        &place.endpoint,
        &me(),
        &allow_this_process(),
        &start,
        Duration::from_secs(60),
    )
    .unwrap_err();
    assert_eq!(
        refused,
        ConnectError::Channel(ChannelError::Io(io::ErrorKind::PermissionDenied))
    );
    assert_eq!(started.get(), 1);
}

#[test]
fn neg_connect_error_words_differ() {
    let words = [
        ConnectError::NotRunning,
        ConnectError::NotNika(ServerCheckError::ForeignOwner),
        ConnectError::Channel(ChannelError::Unsupported),
        ConnectError::NotNika(ServerCheckError::Unreadable),
        ConnectError::NotNika(ServerCheckError::NotNika { exe: None }),
    ]
    .map(|e| e.to_string());
    for (i, a) in words.iter().enumerate() {
        assert_ne!(a.as_str(), "");
        for b in &words[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[cfg(unix)]
mod unix {
    //! Tests that need a socket file: its kind, its owner and the link it may be reached by.

    use std::fs;
    use std::os::unix::fs::symlink;

    use super::{
        ConnectError, Endpoint, Listener, Place, Recorder, ServerCheckError, allow_this_process,
        connect_checked, me, other_owner,
    };
    use crate::channel::ChannelError;
    use crate::channel::check::socket_file_is_mine;
    use std::io;

    #[test]
    fn pos_socket_file_of_this_user_passes() {
        let place = Place::new();
        let _listener = Listener::bind(&place.endpoint).unwrap();
        assert_eq!(socket_file_is_mine(&place.endpoint, &me()), Ok(()));
    }

    #[test]
    fn neg_socket_file_of_another_owner() {
        let place = Place::new();
        let _listener = Listener::bind(&place.endpoint).unwrap();
        let check = Recorder::default();
        // `me` is a user that does not own the socket file.
        let refused = connect_checked(&place.endpoint, &other_owner(), &check).unwrap_err();
        assert_eq!(
            refused,
            ConnectError::NotNika(ServerCheckError::ForeignOwner)
        );
        assert_eq!(check.asked(), 0);
        assert_eq!(
            socket_file_is_mine(&place.endpoint, &other_owner()),
            Err(ConnectError::NotNika(ServerCheckError::ForeignOwner))
        );
    }

    #[test]
    fn neg_socket_path_that_is_a_link_is_refused() {
        let place = Place::new();
        let _listener = Listener::bind(&place.endpoint).unwrap();
        let link = place.socket().with_file_name("link.sock");
        symlink(place.socket(), &link).unwrap();
        // The link leads to a live socket of this user, and still the path is refused: a link
        // is read as a link, never followed.
        let endpoint = Endpoint::Unix(link);
        let check = Recorder::default();
        assert_eq!(
            connect_checked(&endpoint, &me(), &check).unwrap_err(),
            ConnectError::NotNika(ServerCheckError::ForeignOwner)
        );
        assert_eq!(check.asked(), 0);
        // The same socket by its own path passes.
        assert!(connect_checked(&place.endpoint, &me(), &allow_this_process()).is_ok());
    }

    #[test]
    fn neg_a_path_that_is_not_a_socket_is_refused() {
        let place = Place::new();
        fs::write(place.socket(), b"not a socket").unwrap();
        assert_eq!(
            socket_file_is_mine(&place.endpoint, &me()),
            Err(ConnectError::NotNika(ServerCheckError::ForeignOwner))
        );
    }

    #[test]
    fn neg_a_vanished_socket_file_is_not_a_missing_host() {
        let place = Place::new();
        // No file: the answer is an error of the channel, never `NotRunning`, which would start
        // a host.
        assert_eq!(
            socket_file_is_mine(&place.endpoint, &me()),
            Err(ConnectError::Channel(ChannelError::Io(
                io::ErrorKind::NotFound
            )))
        );
    }
}
