//! A scripted peer: a real listener that answers as the test says, and the road that leads to it.

use std::collections::VecDeque;
use std::io::{self, Read, Write as _};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nika_kernel::error::ErrorBody;
use nika_kernel::frame::{read_frame, write_frame};
use nika_kernel::proto::{Answer, Request};
use nika_platform::channel::{
    Conn, Endpoint, FakeServerCheck, Listener, ServerCheck, ServerCheckError, ServerPeer,
    connect_checked,
};
use nika_platform::procinfo::ProcStart;
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::{Value, json};

use super::super::road::{Road, RoadError};

/// The longest a test waits for anything.
pub(super) const DEADLINE: Duration = Duration::from_secs(5);

/// What the peer does with a request.
pub(super) enum Do {
    Reply(Value),
    Refuse(ErrorBody),
    /// Answers, then sends these frames on the same connection.
    ReplyThen(Value, Vec<Value>),
    Nothing,
    /// Writes these bytes as they are.
    Raw(Vec<u8>),
}

/// A request the peer read, and the number of its connection, from 0 in the order of the accepts.
#[derive(Debug, Clone)]
pub(super) struct Asked {
    pub(super) conn: usize,
    pub(super) op: String,
    pub(super) args: Value,
}

/// What a host that is well answers.
pub(super) fn well(asked: &Asked) -> Do {
    if asked.op == "hello" {
        Do::Reply(json!({
            "proto": [1, 0],
            "host": {"version": "1.0.0", "pid": 1},
            "caller": {"kind": "user"}
        }))
    } else {
        Do::Reply(json!({}))
    }
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits until `ready`, and says what it waited for when it does not come.
pub(super) fn wait_for(what: &str, ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < DEADLINE, "waited in vain for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn join(thread: JoinHandle<()>, what: &str) {
    wait_for(what, || thread.is_finished());
    let _ = thread.join();
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// `None` once the connection has ended and the peer has closed it.
    conns: Mutex<Vec<Option<Conn>>>,
    asked: Mutex<Vec<Asked>>,
    ended: Mutex<Vec<usize>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

pub(super) struct Peer {
    endpoint: Endpoint,
    shared: Arc<Shared>,
    accept: Mutex<Option<JoinHandle<()>>>,
    _temp: TempDir,
}

impl Peer {
    pub(super) fn start(script: impl Fn(&Asked) -> Do + Send + Sync + 'static) -> Arc<Self> {
        Self::slow(Duration::ZERO, script)
    }

    /// A peer that takes only a little at a time, and waits `pause` before each take.
    pub(super) fn slow(
        pause: Duration,
        script: impl Fn(&Asked) -> Do + Send + Sync + 'static,
    ) -> Arc<Self> {
        let temp = TempDir::new().unwrap();
        let endpoint = if cfg!(windows) {
            let name = temp.path().file_name().unwrap().to_string_lossy();
            Endpoint::Pipe(format!(r"\\.\pipe\nika-test-link-{name}"))
        } else {
            Endpoint::Unix(temp.path().join("peer.sock"))
        };
        let listener = Listener::bind(&endpoint).unwrap();
        let shared = Arc::new(Shared::default());
        let script = Arc::new(script);
        let for_accept = Arc::clone(&shared);
        let accept = thread::spawn(move || {
            let mut number = 0;
            loop {
                let accepted = listener.accept();
                if for_accept.stop.load(Ordering::SeqCst) {
                    break;
                }
                // An error is about one client, one that is gone already: the next may come.
                let Ok(accepted) = accepted else { continue };
                let conn = accepted.conn;
                lock(&for_accept.conns).push(Some(conn.try_clone().unwrap()));
                let (shared, script) = (Arc::clone(&for_accept), Arc::clone(&script));
                let serve = thread::spawn(move || serve(&shared, number, conn, pause, &*script));
                lock(&for_accept.threads).push(serve);
                number += 1;
            }
        });
        Arc::new(Self {
            endpoint,
            shared,
            accept: Mutex::new(Some(accept)),
            _temp: temp,
        })
    }

    pub(super) fn asked(&self) -> Vec<Asked> {
        lock(&self.shared.asked).clone()
    }

    /// Whether the client has ended the connection `number`, or the peer has.
    pub(super) fn ended(&self, number: usize) -> bool {
        lock(&self.shared.ended).contains(&number)
    }

    pub(super) fn hang_up(&self, number: usize) {
        if let Some(Some(conn)) = lock(&self.shared.conns).get(number) {
            let _ = conn.shutdown();
        }
    }

    /// Stops listening, then ends every connection.
    pub(super) fn die(&self) {
        let Some(accept) = lock(&self.accept).take() else {
            return;
        };
        self.shared.stop.store(true, Ordering::SeqCst);
        let wake = Conn::connect(&self.endpoint);
        join(accept, "the peer to stop listening");
        drop(wake);
        for conn in lock(&self.shared.conns).drain(..).flatten() {
            let _ = conn.shutdown();
        }
        let threads: Vec<_> = lock(&self.shared.threads).drain(..).collect();
        for thread in threads {
            join(thread, "a connection of the peer to end");
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.die();
    }
}

/// Reads at most a little at a time, after a pause; with no pause, as the connection does.
struct Paced<'a> {
    conn: &'a mut Conn,
    pause: Duration,
}

impl Read for Paced<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pause.is_zero() {
            return self.conn.read(buf);
        }
        thread::sleep(self.pause);
        let most = buf.len().min(2048);
        self.conn.read(&mut buf[..most])
    }
}

fn serve(
    shared: &Shared,
    number: usize,
    mut conn: Conn,
    pause: Duration,
    script: &dyn Fn(&Asked) -> Do,
) {
    while let Ok(frame) = read_frame(&mut Paced {
        conn: &mut conn,
        pause,
    }) {
        let request: Request = serde_json::from_slice(&frame).unwrap();
        let asked = Asked {
            conn: number,
            op: request.op,
            args: request.args,
        };
        lock(&shared.asked).push(asked.clone());
        let id = request.id;
        let (answer, then) = match script(&asked) {
            Do::Reply(data) => (Answer::Ok { id, data }, Vec::new()),
            Do::ReplyThen(data, frames) => (Answer::Ok { id, data }, frames),
            Do::Refuse(err) => (Answer::Err { id, err }, Vec::new()),
            Do::Nothing => continue,
            Do::Raw(bytes) => {
                let _ = conn.write_all(&bytes);
                continue;
            }
        };
        let _ = write_frame(&mut conn, &serde_json::to_vec(&answer).unwrap());
        for frame in then {
            let _ = write_frame(&mut conn, &serde_json::to_vec(&frame).unwrap());
        }
    }
    // As a host does, the peer closes its end of a connection that has ended. On macOS only this
    // is sure to wake a read of the other end that met its own shutdown.
    if let Some(kept) = lock(&shared.conns).get_mut(number) {
        kept.take();
    }
    lock(&shared.ended).push(number);
}

/// A road to a [`Peer`], which counts what it is asked for.
pub(super) struct PeerRoad {
    endpoint: Endpoint,
    /// Set for a road whose check refuses the peer.
    refuses: Option<Arc<Shared>>,
    /// What the next tries answer instead of connecting; `None` lets one connect.
    pub(super) faults: Mutex<VecDeque<Option<RoadError>>>,
    /// The tries that may start a host.
    pub(super) starts: AtomicUsize,
    /// The next try that may start a host waits here.
    pub(super) gate: Mutex<Option<Receiver<()>>>,
}

impl PeerRoad {
    pub(super) fn to(peer: &Peer) -> Arc<Self> {
        Self::with(peer, None)
    }

    /// A road on which the peer is another program.
    pub(super) fn refusing(peer: &Peer) -> Arc<Self> {
        Self::with(peer, Some(Arc::clone(&peer.shared)))
    }

    fn with(peer: &Peer, refuses: Option<Arc<Shared>>) -> Arc<Self> {
        Arc::new(Self {
            endpoint: peer.endpoint.clone(),
            refuses,
            faults: Mutex::default(),
            starts: AtomicUsize::new(0),
            gate: Mutex::default(),
        })
    }
}

/// Refuses the server, but only once the peer has the connection, so that a byte the client sent
/// would reach it.
struct Refusing(Arc<Shared>);

impl ServerCheck for Refusing {
    fn check_peer(&self, _peer: &ServerPeer) -> Result<(), ServerCheckError> {
        wait_for("the peer to accept", || !lock(&self.0.conns).is_empty());
        Err(ServerCheckError::NotNika { exe: None })
    }

    fn is_live_host(&self, _pid: u32, _start: ProcStart) -> Result<bool, ServerCheckError> {
        Ok(false)
    }
}

impl Road for Arc<PeerRoad> {
    fn connect(&self, start: bool) -> Result<Conn, RoadError> {
        if start {
            self.starts.fetch_add(1, Ordering::SeqCst);
            if let Some(gate) = lock(&self.gate).take() {
                let _ = gate.recv_timeout(DEADLINE);
            }
        }
        if let Some(fault) = lock(&self.faults).pop_front().flatten() {
            return Err(fault);
        }
        let check: Box<dyn ServerCheck> = match &self.refuses {
            Some(shared) => Box::new(Refusing(Arc::clone(shared))),
            // The peer runs in this process.
            None => Box::new(FakeServerCheck {
                allowed: vec![std::process::id()],
            }),
        };
        let me = current_owner().unwrap();
        connect_checked(&self.endpoint, &me, &*check).map_err(RoadError::Connect)
    }
}
