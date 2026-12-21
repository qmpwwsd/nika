//! The sockets of the listener: the accept thread, the workers that read one request each, and the
//! sink that writes the answer.
//!
//! One accept thread hands each connection to a fixed pool of workers through a bounded queue; a
//! full queue closes the new connection at once, so a flood costs a close and not a thread. A worker
//! reads one request under deadlines for the whole header phase and the whole body phase (a client
//! that sends a byte at a time is cut all the same), checks it ([`super::http`]), and gives the call
//! to the router. The answer is written by the parker ([`Parker`]), so a worker is free again after
//! 50 ms even when the call is held.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use nika_claude::hook::MAX_HOOK_BODY_BYTES;
use nika_kernel::ids::AgentId;

use super::http::{self, Admitted, HEAD_TOO_LONG, OK_RESPONSE, Refusal};
use crate::features::hooks::domain::{HookCall, HookRefusals, HookReply, ReplySink};
use crate::features::hooks::infra::parker::Parker;

/// What a connection is counted as when it finds the queue full: closed at once, with no answer.
const BUSY: (u16, &str) = (503, "busy");

/// The token check: the agent whose hook token this is, or `None` for any other text. The only
/// place a token is compared; the host backs it with the agent table.
pub(crate) type HookAuth = Arc<dyn Fn(&str) -> Option<AgentId> + Send + Sync>;

/// The limits of the listener. The defaults are the contract's; a test narrows one.
#[derive(Debug, Clone)]
pub(crate) struct H1Limits {
    /// Worker threads, one request at a time each.
    pub(crate) workers: usize,
    /// Connections that wait for a worker. A full queue closes the next one.
    pub(crate) queue: usize,
    /// The whole time the head may take to arrive.
    pub(crate) header_timeout: Duration,
    /// The whole time the body may take to arrive.
    pub(crate) body_timeout: Duration,
    /// How long a write of an answer may take.
    pub(crate) write_timeout: Duration,
    /// Header lines, the request line not counted.
    pub(crate) max_headers: usize,
    /// Bytes of the head, the blank line included.
    pub(crate) max_header_bytes: usize,
    /// Bytes of the body.
    pub(crate) max_body: usize,
}

impl Default for H1Limits {
    fn default() -> Self {
        Self {
            workers: 16,
            queue: 64,
            header_timeout: Duration::from_secs(2),
            body_timeout: Duration::from_secs(10),
            write_timeout: Duration::from_secs(2),
            max_headers: 32,
            max_header_bytes: 8192,
            max_body: MAX_HOOK_BODY_BYTES,
        }
    }
}

/// What the listener needs from the host.
pub(crate) struct H1Wiring {
    /// Where an accepted call goes: the router's ingress.
    pub(crate) sink: Sender<HookCall>,
    /// The check of a token.
    pub(crate) auth: HookAuth,
    /// Writes the answers of held calls.
    pub(crate) parker: Parker,
    /// Told of every refusal, with its status and a constant reason.
    pub(crate) refusals: HookRefusals,
    /// The limits.
    pub(crate) limits: H1Limits,
}

/// A bound listener that does not accept yet: the port is known, so the host can hand out hook
/// URLs and fail its start when there is none.
pub(crate) struct H1Listener {
    listener: TcpListener,
    port: u16,
}

impl H1Listener {
    /// Binds `127.0.0.1` on a port the OS picks.
    ///
    /// # Errors
    ///
    /// The OS error when the socket cannot be bound.
    pub(crate) fn bind() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        Ok(Self { listener, port })
    }

    /// The port that hooks are posted to.
    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    /// Starts the accept thread and the workers.
    ///
    /// # Errors
    ///
    /// The OS error when a thread cannot be started. What was started ends by itself.
    pub(crate) fn start(self, wiring: H1Wiring) -> io::Result<H1Handle> {
        let H1Wiring {
            sink,
            auth,
            parker,
            refusals,
            limits,
        } = wiring;
        let live = Arc::new(Live::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (queue, waiting) = mpsc::sync_channel(limits.queue);
        let waiting = Arc::new(Mutex::new(waiting));
        let shared = Arc::new(Shared {
            host: format!("127.0.0.1:{}", self.port),
            sink,
            auth,
            parker,
            refusals: Arc::clone(&refusals),
            limits: limits.clone(),
            live: Arc::clone(&live),
        });
        for n in 0..limits.workers {
            let (shared, waiting) = (Arc::clone(&shared), Arc::clone(&waiting));
            thread::Builder::new()
                .name(format!("hook-h1-worker-{n}"))
                .spawn(move || work(&shared, &waiting))?;
        }
        let stopped = Arc::clone(&stop);
        thread::Builder::new()
            .name("hook-h1-accept".to_owned())
            .spawn(move || accept(&self.listener, &stopped, &queue, &refusals))?;
        Ok(H1Handle {
            port: self.port,
            stop,
            live,
        })
    }
}

/// A running listener. Dropping it stops it.
pub(crate) struct H1Handle {
    port: u16,
    stop: Arc<AtomicBool>,
    live: Arc<Live>,
}

impl H1Handle {
    /// Stops taking new connections. A request that a worker has read already is still answered,
    /// and the router decides what becomes of a call that comes late. Calling it again does
    /// nothing.
    pub(crate) fn stop(&self) {
        if self.stop.swap(true, Ordering::AcqRel) {
            return;
        }
        // The accept thread sleeps in `accept`: a connection of our own wakes it, and it sees the
        // flag and ends, which closes the socket.
        let wake = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let _ = TcpStream::connect_timeout(&wake, Duration::from_millis(500));
    }

    /// Waits until every call that was handed to the router has been answered on its socket, or
    /// `limit` has passed. `true` when none waits any more.
    pub(crate) fn wait_replies(&self, limit: Duration) -> bool {
        self.live.wait_none(limit)
    }
}

impl Drop for H1Handle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The calls that wait for an answer on a socket, counted: from the moment a call is handed over
/// to the moment its answer is written or its sink is dropped.
#[derive(Default)]
struct Live {
    count: Mutex<usize>,
    none: Condvar,
}

impl Live {
    fn count(&self) -> MutexGuard<'_, usize> {
        self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enter(self: &Arc<Self>) -> LiveGuard {
        *self.count() += 1;
        LiveGuard(Arc::clone(self))
    }

    fn wait_none(&self, limit: Duration) -> bool {
        let count = self.count();
        let (count, _) = self
            .none
            .wait_timeout_while(count, limit, |waiting| *waiting > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *count == 0
    }
}

/// One call counted in [`Live`].
struct LiveGuard(Arc<Live>);

impl Drop for LiveGuard {
    fn drop(&mut self) {
        let mut count = self.0.count();
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.0.none.notify_all();
        }
    }
}

/// What every worker shares.
struct Shared {
    /// The one `Host` that passes.
    host: String,
    sink: Sender<HookCall>,
    auth: HookAuth,
    parker: Parker,
    refusals: HookRefusals,
    limits: H1Limits,
    live: Arc<Live>,
}

/// Why a request stops before it is a call.
enum Stop {
    /// Refused with a status.
    Refuse(Refusal),
    /// Too slow: closed with no answer, and logged as 408.
    Timeout,
    /// The client went away: closed with no answer, and not logged.
    Gone,
}

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Self {
        Self::Refuse(refusal)
    }
}

/// The accept thread: queues each connection, or closes it when the queue is full.
fn accept(
    listener: &TcpListener,
    stop: &AtomicBool,
    queue: &SyncSender<TcpStream>,
    refusals: &HookRefusals,
) {
    loop {
        let accepted = listener.accept();
        if stop.load(Ordering::Acquire) {
            return;
        }
        if let Ok((stream, _)) = accepted {
            match queue.try_send(stream) {
                Ok(()) => {}
                Err(TrySendError::Full(turned_away)) => {
                    refusals(BUSY.0, BUSY.1);
                    drop(turned_away);
                }
                Err(TrySendError::Disconnected(_)) => return,
            }
        } else {
            // A connection that failed before it was accepted, or no descriptor to give it: wait a
            // moment rather than spin on the same error.
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// A worker: serves the connections of the queue one after the other until the queue is closed.
fn work(shared: &Shared, waiting: &Mutex<Receiver<TcpStream>>) {
    loop {
        let next = waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv();
        let Ok(stream) = next else {
            return;
        };
        serve(shared, stream);
    }
}

/// Reads one request from `stream`, and answers or refuses it.
fn serve(shared: &Shared, mut stream: TcpStream) {
    // Small answers should not wait for more; a failure to say so changes nothing else.
    let _ = stream.set_nodelay(true);
    match read_request(shared, &mut stream) {
        Ok(call) => hand_over(shared, stream, call),
        Err(Stop::Refuse(refusal)) => {
            (shared.refusals)(refusal.status, refusal.reason);
            refuse(shared, stream, refusal);
        }
        Err(Stop::Timeout) => (shared.refusals)(408, "timeout"),
        Err(Stop::Gone) => {}
    }
}

/// A request that passed every check: whose it is, and what it says.
struct Request {
    admitted: Admitted,
    body: serde_json::Value,
}

fn read_request(shared: &Shared, stream: &mut TcpStream) -> Result<Request, Stop> {
    let limits = &shared.limits;
    let (head, prefix) = read_head(stream, limits)?;
    let head = http::parse_head(&head, limits.max_headers)?;
    let admitted = head.admit(&shared.host, shared.auth.as_ref(), limits.max_body)?;
    let body = read_body(stream, prefix, admitted.length, limits.body_timeout)?;
    let hook = http::parse_body(admitted.event, &body)?;
    Ok(Request {
        admitted,
        body: hook.body,
    })
}

/// One read that ends by `deadline`. The socket's own timeout is set to the time that is left
/// before each read, so the deadline is one for the phase and not for each read.
fn read_before(stream: &mut TcpStream, buf: &mut [u8], deadline: Instant) -> Result<usize, Stop> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        // A timeout of zero is an error for the socket, and the time is up anyway.
        if left.is_zero() {
            return Err(Stop::Timeout);
        }
        stream
            .set_read_timeout(Some(left))
            .map_err(|_| Stop::Gone)?;
        match stream.read(buf) {
            Ok(0) => return Err(Stop::Gone),
            Ok(n) => return Ok(n),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err(Stop::Timeout);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Err(Stop::Gone),
        }
    }
}

/// Reads up to the blank line that ends the head, and gives the head and whatever of the body came
/// with it.
fn read_head(stream: &mut TcpStream, limits: &H1Limits) -> Result<(Vec<u8>, Vec<u8>), Stop> {
    let deadline = Instant::now() + limits.header_timeout;
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    loop {
        let read = read_before(stream, &mut chunk, deadline)?;
        // The blank line may be split between two reads.
        let from = buf.len().saturating_sub(3);
        buf.extend_from_slice(&chunk[..read]);
        if let Some(end) = http::head_end(&buf, from) {
            // The blank line counts toward the limit; the bytes after it are the body's.
            if end + 4 > limits.max_header_bytes {
                return Err(HEAD_TOO_LONG.into());
            }
            let prefix = buf.split_off(end + 4);
            buf.truncate(end);
            return Ok((buf, prefix));
        }
        if buf.len() > limits.max_header_bytes {
            return Err(HEAD_TOO_LONG.into());
        }
    }
}

/// Reads the body: `length` bytes, of which `body` has the first ones. Bytes past `length` belong
/// to no request and are dropped.
fn read_body(
    stream: &mut TcpStream,
    mut body: Vec<u8>,
    length: usize,
    timeout: Duration,
) -> Result<Vec<u8>, Stop> {
    body.truncate(length);
    let deadline = Instant::now() + timeout;
    let mut chunk = [0_u8; 8192];
    while body.len() < length {
        let want = (length - body.len()).min(chunk.len());
        let read = read_before(stream, &mut chunk[..want], deadline)?;
        body.extend_from_slice(&chunk[..read]);
    }
    Ok(body)
}

/// Gives the call to the router and has the parker write its answer.
fn hand_over(shared: &Shared, stream: TcpStream, request: Request) {
    // Counted before the router has the call, so a call the router can hold is always counted.
    let counted = shared.live.enter();
    let (reply, answer) = mpsc::channel();
    let call = HookCall {
        agent: request.admitted.agent,
        event: request.admitted.event.as_str(),
        body: request.body,
        reply,
    };
    // A router that has gone drops the call, and with it the reply end: the parker answers `{}`.
    let _ = shared.sink.send(call);
    let sink = TcpSink {
        stream,
        write_timeout: shared.limits.write_timeout,
        _counted: counted,
    };
    shared.parker.answer(Box::new(sink), answer);
}

/// The answer of one call, written on its socket.
struct TcpSink {
    stream: TcpStream,
    write_timeout: Duration,
    _counted: LiveGuard,
}

impl ReplySink for TcpSink {
    fn send(mut self: Box<Self>, _reply: HookReply) {
        // `Empty` and `Refused` are both `{}` (Ruling P6): Claude then goes on with its own dialog.
        write_and_close(&mut self.stream, OK_RESPONSE, self.write_timeout);
        drain_now(&mut self.stream);
    }
}

/// Writes `response` and closes the sending half, so the client reads the answer and then the end.
/// A client that is gone is not an error.
fn write_and_close(stream: &mut TcpStream, response: &[u8], timeout: Duration) {
    let _ = stream.set_write_timeout(Some(timeout));
    let _ = stream.write_all(response);
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
}

/// Reads what the client already sent and nobody read, without waiting. Closing a socket with
/// unread bytes resets the connection, which can destroy the answer on its way.
fn drain_now(stream: &mut TcpStream) {
    if stream.set_nonblocking(true).is_err() {
        return;
    }
    let mut chunk = [0_u8; 4096];
    let mut total = 0_usize;
    while total < 64 * 1024 {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => total += n,
        }
    }
}

/// Writes a refusal, and then waits a moment for the client to read it and close (for as long as
/// 100 ms, and for at most 64 KiB of what the client is still sending), so the close is not a reset.
fn refuse(shared: &Shared, mut stream: TcpStream, refusal: Refusal) {
    let response = http::refusal_response(refusal);
    write_and_close(
        &mut stream,
        response.as_bytes(),
        shared.limits.write_timeout,
    );
    let deadline = Instant::now() + Duration::from_millis(100);
    let mut chunk = [0_u8; 4096];
    let mut total = 0_usize;
    while total < 64 * 1024 {
        match read_before(&mut stream, &mut chunk, deadline) {
            Ok(n) => total += n,
            Err(_) => return,
        }
    }
}
