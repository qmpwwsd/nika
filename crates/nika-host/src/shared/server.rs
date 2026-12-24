//! The channel server: accepts connections, one thread each, and runs their frames through the
//! pipeline.
//!
//! The server drops a connection whose peer runs as another user before it reads a byte (spec
//! 4.2). It never stops for one client: a failed accept, a client that goes away, a thread that
//! cannot be started or a frame that is cut short each end that one connection only. It can tell
//! a watcher of each connection that opens and closes, which is what the host's idle clock
//! counts, and a stop hook once it has answered a `shutdown` that was allowed.
//!
//! It holds its clients to the limits of S7 ([`ServerLimits`]): at most 32 connection threads,
//! two of them kept for the app (up to 34 while refusals run, so that refusals cannot take the
//! app's two); two connections for an agent and its hooks together, and two for all the clients
//! whose process tree could not be read; and an idle close for every connection that is not the
//! app's. Each subscribed connection runs one thread more, its event writer, which these counts
//! leave out. A client with no slot is told `conflict` `limit`, and one for which there is not
//! even a thread is closed unread.
//!
//! Every frame the server writes has a deadline ([`send_within`]), and a connection whose frame
//! misses it is closed. An op may take its connection over after its OK answer
//! ([`Takeover`](crate::shared::takeover::Takeover)); the connection then keeps its thread and
//! its places until the take-over returns.
//!
//! Each client is read once, when it is accepted ([`Arrival`]), and counted then, before a frame
//! of it is read: a connection from an agent's process tree counts against that agent whether or
//! not it ever says `hello` (owner decision R-27). `hello` decides with the same facts.
//!
//! A server with an [`EventBus`] also pushes events. A connection that subscribed gets a writer
//! thread of its own ([`EventWriter`]), and from then on each of its frames, answer or event, is
//! written whole under one lock within [`WRITE_LIMIT`]. A client that does not take a frame in
//! that time loses the connection, and only that client.

use std::convert::Infallible;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::frame::read_frame;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{Answer, PROTO_REASON};
use nika_platform::channel::{Accepted, ChannelError, Conn, Listener};
use nika_platform::user::Owner;
use serde::Serialize;
use serde_json::{Value, from_slice, json};

use crate::DEFAULT_CONN_IDLE;
use crate::shared::caller::{AcceptedView, Caller, ChainResult, PeerFacts};
use crate::shared::deadline::{Until, send_within};
use crate::shared::events::{EventBus, Mailbox};
use crate::shared::limiter::CallerKey;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, Pipeline, PipelineOutcome, RequestCtx, refusal};
use crate::shared::slots::{Admission, Counted, CountedSlot, Slot, Slots};
use crate::shared::takeover::{Left, Streams};

/// How long the accept loop waits after a failure that is not about one client, so a fault that
/// lasts (no descriptors left) does not make it spin.
const ACCEPT_RETRY: Duration = Duration::from_millis(50);

/// How long a client that gets no slot has to send the frame that is answered.
const REFUSAL_WAIT: Duration = Duration::from_secs(2);

/// How long writing one frame may take in all: an answer, a refusal or an event. Also the limit
/// of the answer of a held hook call, on either transport, as the thread that writes it serves
/// every held call. A taken over connection has a limit of its own
/// ([`STREAM_WRITE_LIMIT`](crate::shared::takeover::STREAM_WRITE_LIMIT)).
pub(crate) const WRITE_LIMIT: Duration = Duration::from_secs(2);

/// What the connections of one host may take (S7).
///
/// At most `max_threads` connection threads run, with one exception that keeps the app's slots the
/// app's: the threads that refuse clients are among the `max_threads`, so they can fill the limit
/// while a slot of the app's is free, and the app takes that slot all the same. So at most
/// `max_threads + app_reserved` threads run, 34 with the standard limits, and one event writer
/// more for each subscribed connection. `refusal_wait`
/// (2 seconds) bounds the read of a refusal, and [`WRITE_LIMIT`] its write, as every other. So
/// the count is back to `max_threads` once the refusal's read deadline and its write end, and no
/// new refusal starts until there is room under `max_threads` again. A taken over connection
/// keeps its thread for as long as it runs.
///
/// `per_agent` counts a connection at its accept, by the agent's process tree it comes from,
/// whether or not it ever sends a `hello`. Beyond it an agent holds at most one refusing thread,
/// for `refusal_wait` plus its write. All the clients whose process tree could not be read share one
/// such count and one such thread ([`Counted::Unresolved`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ServerLimits {
    /// Connection threads at once: a client that would need one more is closed unread, unless it
    /// is the app and one of its slots is free.
    pub(crate) max_threads: u32,
    /// How many of those are kept for the desktop app.
    pub(crate) app_reserved: u32,
    /// How many connections one agent and its hooks may have between them, and how many all the
    /// clients with an unread process tree may have between them.
    pub(crate) per_agent: u32,
    /// How long a connection may send nothing before it is closed, unless its `hello` made it
    /// the app or it is taken over.
    pub(crate) idle_close: Duration,
    /// How long a client that gets no slot has to send the frame that is answered.
    pub(crate) refusal_wait: Duration,
}

impl Default for ServerLimits {
    fn default() -> Self {
        Self {
            max_threads: 32,
            app_reserved: 2,
            per_agent: 2,
            idle_close: DEFAULT_CONN_IDLE,
            refusal_wait: REFUSAL_WAIT,
        }
    }
}

/// What a connection did to the number of open ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Connection {
    /// One more is open.
    Opened,
    /// One less is open.
    Closed,
}

/// Told of every connection that opens and closes.
pub(crate) type ConnectionWatch = Arc<dyn Fn(Connection) + Send + Sync>;

/// Told that the host has to stop.
pub(crate) type StopHook = Arc<dyn Fn() + Send + Sync>;

/// Whether the client of these facts runs the desktop app: what gives it a reserved slot. It does
/// not make it the app: `hello` decides who a connection is, from the same facts.
pub(crate) type AppCheck = Arc<dyn Fn(&PeerFacts) -> bool + Send + Sync>;

/// Reads what is known of a client that was just accepted. `hello` decides who the connection is
/// with these facts.
pub(crate) type Arrival = Arc<dyn Fn(&AcceptedView) -> PeerFacts + Send + Sync>;

/// What the server refused, for the host's log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// A connection that was not served: `reason` is the constant reason of its refusal, for
    /// example `limit`.
    Connection {
        /// The refusal's constant reason.
        reason: &'static str,
    },
    /// A request that was answered `forbidden`.
    Forbidden {
        /// The op that was asked.
        op: OpName,
        /// A word for the caller the host took the client for, `none` before an accepted `hello`.
        caller: &'static str,
    },
}

/// Told of every connection the server refuses and of every request it answers `forbidden`, before
/// the client can see the answer. It may be called from every thread at once.
pub(crate) type RefusalSink = Arc<dyn Fn(Refused) + Send + Sync>;

/// The `reason` of the `conflict` that refuses a connection for want of a slot.
const LIMIT_REASON: &str = ConflictReason::Limit.as_str();

/// A connection refused for the limit: no slot, no thread, or no place left in its count.
const LIMIT_REFUSED: Refused = Refused::Connection {
    reason: LIMIT_REASON,
};

/// What a connection thread needs, shared by all of them.
pub(crate) struct Server {
    owner: Owner,
    pipeline: Arc<Pipeline>,
    table: Arc<OpTable>,
    watch: ConnectionWatch,
    stop: StopHook,
    slots: Arc<Slots>,
    is_app: AppCheck,
    arrival: Arrival,
    refusals: RefusalSink,
    bus: Option<Arc<EventBus>>,
    streams: Streams,
}

/// What a connection thread needs to serve its frames.
struct Serving {
    pipeline: Arc<Pipeline>,
    table: Arc<OpTable>,
    stop: StopHook,
    refusals: RefusalSink,
    idle_close: Duration,
}

impl Server {
    /// A server for the user `owner` that answers with `table` through `pipeline`, with the
    /// standard limits and no client that is the app.
    pub(crate) fn new(owner: Owner, pipeline: Arc<Pipeline>, table: Arc<OpTable>) -> Self {
        Self {
            owner,
            pipeline,
            table,
            watch: Arc::new(|_| {}),
            stop: Arc::new(|| {}),
            slots: Slots::new(ServerLimits::default()),
            is_app: Arc::new(|_| false),
            arrival: Arc::new(|accepted| PeerFacts::unread(accepted.pid, accepted.at)),
            refusals: Arc::new(|_| {}),
            bus: None,
            streams: Streams::default(),
        }
    }

    /// Gives every connection a mailbox on `bus`, and pushes to those that subscribe.
    pub(crate) fn events(mut self, bus: Arc<EventBus>) -> Self {
        self.bus = Some(bus);
        self
    }

    /// Tells `refusals` of every refusal from now on.
    pub(crate) fn refusing_to(mut self, refusals: RefusalSink) -> Self {
        self.refusals = refusals;
        self
    }

    /// Holds the connections to `limits` instead of the standard ones.
    pub(crate) fn limited(mut self, limits: ServerLimits) -> Self {
        self.slots = Slots::new(limits);
        self
    }

    /// Gives the app's slots to the clients that `is_app` says run the app.
    pub(crate) fn app_peers(mut self, is_app: AppCheck) -> Self {
        self.is_app = is_app;
        self
    }

    /// Reads each client it accepts with `arrival`. Without it nothing is read, and no `hello`
    /// is accepted.
    pub(crate) fn arriving(mut self, arrival: Arrival) -> Self {
        self.arrival = arrival;
        self
    }

    /// Tells `watch` of every connection from now on.
    pub(crate) fn watched(mut self, watch: ConnectionWatch) -> Self {
        self.watch = watch;
        self
    }

    /// Calls `stop` once an allowed `shutdown` has been answered. Stopping is the hook's job: the
    /// server goes on accepting.
    pub(crate) fn stopped_by(mut self, stop: StopHook) -> Self {
        self.stop = stop;
        self
    }

    /// The names of the pipeline's stages, in order.
    #[cfg(test)]
    pub(crate) fn stage_names(&self) -> Vec<&'static str> {
        self.pipeline.stage_names()
    }

    /// Accepts clients on `listener` on the calling thread, for ever.
    pub(crate) fn serve(&self, listener: &Listener) -> Infallible {
        loop {
            match listener.accept() {
                Ok(accepted) if accepted.peer.owner == self.owner => self.admit(accepted),
                // Another user's connection is dropped here, unread. So is one whose peer's
                // process could not be read: that connection is gone, and the loop goes on.
                Ok(_) | Err(ChannelError::Peer(_)) => {}
                Err(_) => thread::sleep(ACCEPT_RETRY),
            }
        }
    }

    /// Reads who `accepted` is, counts it, and gives it a thread when there is one for it: to
    /// serve it, or to tell it that it has no slot. With none it is dropped here, unread.
    ///
    /// This is the one place where a connection is counted, before any frame of it is read: an
    /// agent's process tree (its hooks among them) takes a place in that agent's count, and never
    /// one of the app's slots. So does a client whose tree could not be read, in the one count of
    /// all such clients; its `hello` is then answered `forbidden`. A host with every thread and
    /// the app's slots taken reads nothing of the client.
    ///
    /// The client is read on the accept loop, before it has a thread. The reading is a bounded
    /// walk up its process tree and no read from the connection, so a client that sends nothing
    /// or dies does not hold the loop.
    fn admit(&self, accepted: Accepted) {
        let mut facts = None;
        let admission = self.slots.admit(|| {
            let read = (self.arrival)(&AcceptedView {
                pid: accepted.peer.pid,
                at: accepted.at,
                start: accepted.pin.start(),
                exe: accepted.pin.verified_program(accepted.at),
            });
            let app = (self.is_app)(&read) && counted_as(&read).is_none();
            facts = Some(read);
            app
        });
        // Not read only by a host that is full, which does not use them.
        let facts = facts.unwrap_or_else(|| PeerFacts::unread(accepted.peer.pid, accepted.at));
        let counted = counted_as(&facts);
        match admission {
            Admission::Serve(slot) => {
                let Some(counted) = counted else {
                    return self.serve_one(accepted, facts, slot, None);
                };
                let Some(place) = self.slots.claim_counted(&counted) else {
                    let max = self.slots.limits.per_agent;
                    let err = too_many_connections(max, max);
                    return self.turn_away(accepted, slot, Some(&counted), err);
                };
                self.serve_one(accepted, facts, slot, Some(place));
            }
            Admission::Refuse { slot, running, max } => {
                let err = too_many_connections(running, max);
                self.turn_away(accepted, slot, counted.as_ref(), err);
            }
            // No thread for it either: the limit is what refuses it, with no answer to give.
            Admission::Full => (self.refusals)(LIMIT_REFUSED),
        }
    }

    /// Answers `accepted` with `err` on a thread that holds `slot`. A count (`counted`) gets one
    /// such thread at a time: its further connections are closed unread.
    fn turn_away(&self, accepted: Accepted, slot: Slot, counted: Option<&Counted>, err: ErrorBody) {
        (self.refusals)(LIMIT_REFUSED);
        let turnaway = match counted {
            Some(counted) => match self.slots.claim_turnaway(counted) {
                Some(turnaway) => Some(turnaway),
                None => return,
            },
            None => None,
        };
        let wait = self.slots.limits.refusal_wait;
        let mut conn = accepted.conn;
        self.on_thread(move |open| {
            refuse(&mut conn, err, wait);
            drop(turnaway);
            drop(slot);
            drop(conn);
            drop(open);
        });
    }

    /// Serves `accepted`, which holds `slot` and, for a counted one, `place`, on a thread of its
    /// own.
    fn serve_one(
        &self,
        accepted: Accepted,
        facts: PeerFacts,
        slot: Slot,
        place: Option<CountedSlot>,
    ) {
        let info = ConnInfo {
            facts,
            _pin: Some(accepted.pin),
        };
        let mut conn = accepted.conn;
        let serving = Serving {
            pipeline: Arc::clone(&self.pipeline),
            table: Arc::clone(&self.table),
            stop: Arc::clone(&self.stop),
            refusals: Arc::clone(&self.refusals),
            idle_close: self.slots.limits.idle_close,
        };
        let mut ctx = RequestCtx::new(info);
        ctx.mailbox = self.bus.as_ref().map(EventBus::mailbox);
        ctx.streams = self.streams.clone();
        self.on_thread(move |open| {
            // Declared here, so that a take-over that panics gives them back before `open` goes.
            let held = (place, slot);
            let parked = match connection(&mut conn, ctx, &serving) {
                Some(Left::Taken(takeover, client)) => {
                    takeover.run(&conn);
                    drop(client);
                    None
                }
                Some(Left::Parked(id, deferred)) => Some((id, deferred)),
                None => None,
            };
            // The places are given back before the client can see the end, but for a failed event
            // write or a take-over that closed: both shut the connection down first, so a client
            // back at once may find its place still taken.
            drop(held);
            // A parked answer is written by a thread that every held call shares, so a connection
            // with no limit on its writes is never handed to it: closed, it is answered to nobody.
            match parked {
                Some((id, deferred)) if conn.set_write_timeout(Some(WRITE_LIMIT)).is_ok() => {
                    // Parked: no thread and no place, but still an open connection until answered.
                    deferred.hand_over(Box::new(move |result| {
                        let answer = match result {
                            Ok(data) => Answer::Ok { id, data },
                            Err(err) => Answer::Err { id, err },
                        };
                        // One limit for the whole frame. An answer it ends is lost with the
                        // connection.
                        send_within(&mut conn, WRITE_LIMIT, &answer);
                        drop(conn);
                        drop(open);
                    }));
                }
                _ => {
                    drop(conn);
                    drop(open);
                }
            }
        });
    }

    /// Runs `work`, which holds one connection, on a thread of its own, and counts it for the
    /// watcher until `work` drops the [`Open`] it is given. A thread that cannot be started drops
    /// the connection, which the client sees as the host closing it.
    fn on_thread(&self, work: impl FnOnce(Open) + Send + 'static) {
        let open = Open::new(Arc::clone(&self.watch));
        let started = thread::Builder::new()
            .name("nika-host-conn".to_owned())
            .spawn(move || work(open));
        drop(started);
    }
}

/// One open connection, counted as long as it lives: a thread that does not start, or that
/// panics, counts it out too.
struct Open(ConnectionWatch);

impl Open {
    fn new(watch: ConnectionWatch) -> Self {
        watch(Connection::Opened);
        Self(watch)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        (self.0)(Connection::Closed);
    }
}

/// Reads frames from `conn` and answers them until the connection ends, or until it has answered
/// a `shutdown` that was allowed. A request whose handler answers later also ends the reading, and
/// so does a take-over once its OK answer is sent: what is [`Left`] is returned, and the
/// connection is not closed.
///
/// A frame error ends it, whatever the error: after a short or failed read the stream is in the
/// middle of a frame and is not read on, and a frame over the limit is not answered. A read that
/// waits longer than the idle limit is such an error.
///
/// `refusals` is told of each refusal before the client can see its answer: an answer of
/// `forbidden` and a `hello` of another protocol.
///
/// A connection that an answer leaves subscribed gets its [`EventWriter`] after that answer, so
/// the answer goes out before the first event. The writer is closed and joined before this
/// returns, whichever way it does.
fn connection(conn: &mut Conn, mut ctx: RequestCtx, serving: &Serving) -> Option<Left> {
    // Every connection may be closed for being quiet until a `hello` makes it the app's. One
    // whose timeout cannot be set is not served.
    if conn.set_read_timeout(Some(serving.idle_close)).is_err() {
        return None;
    }
    let mut events: Option<EventWriter> = None;
    while let Ok(frame) = read_frame(conn) {
        ctx.begin(frame);
        let (mut answer, mut keep_open) = match serving.pipeline.run(&mut ctx, &serving.table) {
            PipelineOutcome::Answer(answer) => (answer, true),
            PipelineOutcome::AnswerAndClose(answer) => (answer, false),
        };
        if let Some(deferred) = ctx.deferred.take() {
            return Some(Left::Parked(ctx.id, deferred));
        }
        if ctx.op == Some(OpName::Hello)
            && matches!(answer, Answer::Ok { .. })
            && let Err(err) = welcome(conn, ctx.key.as_ref())
        {
            answer = Answer::Err { id: ctx.id, err };
            keep_open = false;
        }
        if let Some(refused) = refusal_of(&ctx, &answer, !keep_open) {
            (serving.refusals)(refused);
        }
        // A take-over goes with an OK answer only. Any other drops it here, so its place is free
        // before the client reads that answer.
        let takeover = ctx.takeover.take();
        let takeover = takeover.filter(|_| keep_open && matches!(answer, Answer::Ok { .. }));
        // The event writer may still hold an event it took before an `unsubscribe`. It is ended
        // and joined before the OK answer, after which only the take-over's frames may come.
        if takeover.is_some() {
            drop(events.take());
        }
        // An answer that ends the connection is sent first; one that cannot be sent ends it too.
        let sent = answered(conn, events.as_ref(), &answer);
        // The host stops after its answer is written, and also when it could not be written: the
        // `shutdown` was allowed.
        if stops_the_host(ctx.op, &answer) {
            (serving.stop)();
            break;
        }
        if !sent || !keep_open {
            break;
        }
        if let Some(takeover) = takeover {
            return Some(Left::Taken(takeover, ctx.conn));
        }
        if events.is_none()
            && let Some(mailbox) = ctx.mailbox.as_ref().filter(|mailbox| mailbox.is_wanted())
        {
            // A subscriber that would never get an event is not served on.
            let Ok(writer) = EventWriter::start(conn, mailbox) else {
                break;
            };
            events = Some(writer);
        }
    }
    None
}

/// Writes `answer`, between two events when the connection has an event writer; `false` when the
/// connection is at its end.
fn answered(conn: &mut Conn, events: Option<&EventWriter>, answer: &Answer) -> bool {
    match events {
        Some(writer) => writer.send(answer),
        None => send_within(conn, WRITE_LIMIT, answer),
    }
}

/// The thread `nika-host-events` that pushes a connection's events, and the lock under which that
/// thread and the connection's own write. Dropping it closes the mailbox and joins the thread.
struct EventWriter {
    out: Arc<Mutex<Conn>>,
    mailbox: Arc<Mailbox>,
    thread: Option<JoinHandle<()>>,
}

impl EventWriter {
    /// Starts pushing what waits in `mailbox` over a clone of `conn`.
    fn start(conn: &Conn, mailbox: &Arc<Mailbox>) -> io::Result<Self> {
        let out = Arc::new(Mutex::new(conn.try_clone()?));
        let (writes, takes) = (Arc::clone(&out), Arc::clone(mailbox));
        let thread = thread::Builder::new()
            .name("nika-host-events".to_owned())
            .spawn(move || {
                while let Some(events) = takes.next() {
                    if !events
                        .iter()
                        .all(|event| send_whole(&writes, &takes, event))
                    {
                        return;
                    }
                }
            })?;
        Ok(Self {
            out,
            mailbox: Arc::clone(mailbox),
            thread: Some(thread),
        })
    }

    /// Writes `answer` between two events; `false` when the connection is at its end.
    fn send(&self, answer: &Answer) -> bool {
        send_whole(&self.out, &self.mailbox, answer)
    }
}

impl Drop for EventWriter {
    /// Takes [`WRITE_LIMIT`] at most for each event left in the batch being written.
    fn drop(&mut self) {
        self.mailbox.close();
        if let Some(thread) = self.thread.take() {
            // A writer that panicked has nothing left to end.
            let _ = thread.join();
        }
    }
}

/// Writes `message` as one frame under the lock of `out`, within [`WRITE_LIMIT`] in all. A
/// failure may leave the stream in the middle of a frame, so it ends the connection: the mailbox
/// is closed and the connection shut down, which also ends the read of the connection's thread.
fn send_whole(out: &Mutex<Conn>, mailbox: &Mailbox, message: &impl Serialize) -> bool {
    let mut conn = out.lock().unwrap_or_else(PoisonError::into_inner);
    let sent = send_within(&mut conn, WRITE_LIMIT, message);
    if !sent {
        mailbox.close();
        // Already at its end when this fails.
        let _ = conn.shutdown();
    }
    sent
}

/// The refusal that the log is told of when the connection of `ctx` is about to get `answer`, and
/// `closes` says whether it ends after it: a request answered `forbidden`, whatever stage said
/// so, and a `hello` of another protocol (the stage that refuses it closes the connection).
///
/// The caller is the one the connection has, or `none` when it has none: a `hello` that is refused
/// leaves the connection without one.
fn refusal_of(ctx: &RequestCtx, answer: &Answer, closes: bool) -> Option<Refused> {
    let Answer::Err { err, .. } = answer else {
        return None;
    };
    match (err.code, err.reason.as_deref()) {
        (ErrorCode::Forbidden, _) => Some(Refused::Forbidden {
            op: ctx.op?,
            caller: ctx.caller.as_ref().map_or("none", Caller::log_name),
        }),
        (ErrorCode::Unsupported, Some(PROTO_REASON)) if closes => Some(Refused::Connection {
            reason: PROTO_REASON,
        }),
        _ => None,
    }
}

/// What an accepted `hello` changes for its connection, which the limits count for `key`: the
/// app's may stay quiet as long as it likes. An error is what to answer instead of the welcome,
/// and then the connection ends. With no key the pipeline is broken, and the connection is
/// refused (fail closed).
fn welcome(conn: &Conn, key: Option<&CallerKey>) -> Result<(), ErrorBody> {
    match key {
        Some(CallerKey::App) => conn
            .set_read_timeout(None)
            .map_err(|_| refusal(ErrorCode::Internal)),
        Some(CallerKey::Agent(_) | CallerKey::Hook(_) | CallerKey::User | CallerKey::Outside) => {
            Ok(())
        }
        None => Err(refusal(ErrorCode::Internal)),
    }
}

/// The count the client is part of, by where the walk at the accept found it: its agent's (the
/// agent's own connections and its hooks' together), the one of the unread trees, or none for a
/// client outside every agent.
fn counted_as(facts: &PeerFacts) -> Option<Counted> {
    match &facts.chain {
        ChainResult::Agent(id) => Some(Counted::Agent(id.clone())),
        ChainResult::Unresolved => Some(Counted::Unresolved),
        ChainResult::Root => None,
    }
}

/// Answers the first frame of a client that gets no slot with `err`. The client has
/// `wait` in all to send it.
pub(super) fn refuse(conn: &mut Conn, err: ErrorBody, wait: Duration) {
    let deadline = Instant::now() + wait;
    let Ok(frame) = read_frame(&mut Until { conn, deadline }) else {
        return;
    };
    let id = request_id(&frame);
    send_within(conn, WRITE_LIMIT, &Answer::Err { id, err });
}

/// The `id` of a request frame, or 0 when there is none to read.
fn request_id(frame: &[u8]) -> u32 {
    from_slice::<Value>(frame)
        .ok()
        .and_then(|request| request.get("id")?.as_u64())
        .and_then(|id| u32::try_from(id).ok())
        .unwrap_or(0)
}

/// The refusal of a connection with no slot: `running` of at most `max` are open.
fn too_many_connections(running: u32, max: u32) -> ErrorBody {
    ErrorBody {
        code: ErrorCode::Conflict,
        reason: Some(LIMIT_REASON.to_owned()),
        detail: Some(json!({"scope": "connections", "running": running, "max": max})),
    }
}

/// Whether the host has to stop once `answer` to the request `op` is sent: it is the answer that
/// allows a `shutdown`.
fn stops_the_host(op: Option<OpName>, answer: &Answer) -> bool {
    op == Some(OpName::Shutdown) && matches!(answer, Answer::Ok { .. })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::sync::mpsc::{self, RecvTimeoutError};

    use nika_kernel::error::ErrorCode;
    use nika_kernel::frame::write_frame;
    use nika_kernel::ids::AgentId;
    use nika_kernel::proto::{Request, Topic};
    use nika_platform::channel::Endpoint;
    #[cfg(unix)]
    use nika_platform::private_fs::ensure_private_dir;
    #[cfg(windows)]
    use nika_platform::rand::random_bytes;
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;
    use serde_json::json;

    use super::*;
    use crate::shared::events::EventBus;
    use crate::shared::pipeline::refusal;
    use crate::shared::stages::Decode;

    /// A place of the test's own to listen.
    fn an_endpoint(temp: &TempDir) -> Endpoint {
        #[cfg(unix)]
        let endpoint = {
            let run = temp.path().join("run");
            ensure_private_dir(&run, &current_owner().unwrap()).unwrap();
            Endpoint::Unix(run.join("s.sock"))
        };
        #[cfg(windows)]
        let endpoint = Endpoint::Pipe(format!(
            r"\\.\pipe\nika-test-{:016x}",
            u64::from_be_bytes(random_bytes::<8>().unwrap())
        ));
        #[cfg(windows)]
        let _ = temp;
        endpoint
    }

    /// A connection to a listener of the test's own, for a rule that sets something on it.
    fn a_connection(temp: &TempDir) -> (Listener, Conn) {
        let endpoint = an_endpoint(temp);
        let listener = Listener::bind(&endpoint).unwrap();
        let conn = Conn::connect(&endpoint).unwrap();
        (listener, conn)
    }

    #[test]
    fn neg_a_peer_that_reads_one_byte_at_a_time_does_not_stretch_the_write_limit() {
        let temp = TempDir::new().unwrap();
        let (listener, mut client) = a_connection(&temp);
        let mut server = listener.accept().unwrap().conn;
        // Each byte read wakes the writer, which a limit on each wait alone would start anew.
        let (stop, stopped) = mpsc::channel::<()>();
        let reader = thread::spawn(move || {
            let mut byte = [0_u8; 1];
            while stopped.recv_timeout(Duration::from_millis(5)) == Err(RecvTimeoutError::Timeout) {
                if !matches!(client.read(&mut byte), Ok(1)) {
                    break;
                }
            }
        });
        let (done, written) = mpsc::channel();
        thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_millis(300);
            let mut until = Until {
                conn: &mut server,
                deadline,
            };
            let _ = done.send(until.write_all(&vec![0_u8; 1 << 20]));
        });

        let result = written
            .recv_timeout(Duration::from_secs(5))
            .expect("the write was stretched past its limit");

        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        drop(stop);
        reader.join().unwrap();
    }

    #[test]
    fn neg_an_accepted_hello_with_no_caller_key_is_refused_as_internal() {
        let temp = TempDir::new().unwrap();
        let (_listener, conn) = a_connection(&temp);
        assert_eq!(welcome(&conn, None), Err(refusal(ErrorCode::Internal)));
    }

    #[test]
    fn pos_every_caller_but_one_with_no_key_is_welcomed() {
        let temp = TempDir::new().unwrap();
        let (_listener, conn) = a_connection(&temp);
        let agent = AgentId::from_bytes([1; 8]);
        for key in [
            CallerKey::App,
            CallerKey::User,
            CallerKey::Outside,
            CallerKey::Agent(agent.clone()),
            CallerKey::Hook(agent),
        ] {
            assert_eq!(welcome(&conn, Some(&key)), Ok(()), "{key:?}");
        }
    }

    fn allowed() -> Answer {
        Answer::Ok {
            id: 1,
            data: json!({}),
        }
    }

    fn refused() -> Answer {
        Answer::Err {
            id: 1,
            err: refusal(ErrorCode::Conflict),
        }
    }

    #[test]
    fn pos_an_allowed_shutdown_stops_the_host() {
        assert!(stops_the_host(Some(OpName::Shutdown), &allowed()));
    }

    #[test]
    fn neg_a_refused_shutdown_does_not_stop_the_host() {
        assert!(!stops_the_host(Some(OpName::Shutdown), &refused()));
    }

    #[test]
    fn neg_no_other_request_stops_the_host() {
        for op in [None, Some(OpName::Ping), Some(OpName::Hello)] {
            assert!(!stops_the_host(op, &allowed()), "{op:?}");
        }
    }

    /// The longest any wait of the event tests takes.
    const BOUND: Duration = Duration::from_secs(5);

    /// The op the test host takes as "subscribe": it uses `status` as its stand-in for a
    /// subscribing op.
    const SUBSCRIBE: &str = "status";

    /// A server with an event bus, running until the test process ends.
    struct EventHost {
        endpoint: Endpoint,
        bus: Arc<EventBus>,
        connections: mpsc::Receiver<Connection>,
        _temp: TempDir,
    }

    /// `SUBSCRIBE` subscribes its connection to the agents and, when `publishing`, publishes
    /// `"first"` before the answer is sent.
    fn subscribing_table(bus: &Arc<EventBus>, publishing: bool) -> OpTable {
        let bus = Arc::clone(bus);
        let subscribe = move |ctx: &RequestCtx| {
            let mailbox = ctx.mailbox.as_ref().expect("a server with a bus");
            mailbox.subscribe(&[Topic::Agents]);
            if publishing {
                bus.publish(Topic::Agents, json!("first"));
            }
            Ok(json!({}))
        };
        OpTable::new()
            .with(OpName::Ping, |_| Ok(()), Box::new(|_| Ok(json!({}))))
            .with(OpName::Status, |_| Ok(()), Box::new(subscribe))
    }

    impl EventHost {
        fn start(publishing: bool) -> Self {
            let temp = TempDir::new().unwrap();
            let endpoint = an_endpoint(&temp);
            let listener = Listener::bind(&endpoint).unwrap();
            let bus = EventBus::new();
            let table = Arc::new(subscribing_table(&bus, publishing));
            let pipeline = Arc::new(Pipeline::new(vec![Box::new(Decode::new(table.ops()))]));
            let (seen, connections) = mpsc::channel();
            // No idle close within the test: only the write limit can end a quiet connection.
            let limits = ServerLimits {
                idle_close: Duration::from_secs(60),
                ..ServerLimits::default()
            };
            let server = Server::new(current_owner().unwrap(), pipeline, table)
                .limited(limits)
                .watched(Arc::new(move |connection| {
                    let _ = seen.send(connection);
                }))
                .events(Arc::clone(&bus));
            thread::spawn(move || server.serve(&listener));
            Self {
                endpoint,
                bus,
                connections,
                _temp: temp,
            }
        }

        fn client(&self) -> Conn {
            let conn = Conn::connect(&self.endpoint).unwrap();
            conn.set_read_timeout(Some(BOUND)).unwrap();
            conn.set_write_timeout(Some(BOUND)).unwrap();
            conn
        }

        /// Waits until the server has counted one connection closed.
        fn one_closed(&self) {
            let deadline = Instant::now() + BOUND;
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                let seen = self.connections.recv_timeout(left);
                if seen.expect("no connection was closed") == Connection::Closed {
                    return;
                }
            }
        }
    }

    fn ask(conn: &mut Conn, id: u32, op: &str) {
        let request = Request::new(id, op, json!({}));
        write_frame(conn, &serde_json::to_vec(&request).unwrap()).unwrap();
    }

    fn frame(conn: &mut Conn) -> Value {
        serde_json::from_slice(&read_frame(conn).expect("no frame")).expect("a broken frame")
    }

    #[test]
    fn pos_the_answer_comes_before_the_first_event() {
        let host = EventHost::start(true);
        let mut client = host.client();
        ask(&mut client, 1, SUBSCRIBE);
        assert_eq!(frame(&mut client), json!({"id": 1, "ok": true, "data": {}}));
        assert_eq!(
            frame(&mut client),
            json!({"ev": "agents", "seq": 1, "data": "first"})
        );
    }

    #[test]
    fn pos_answers_and_events_share_one_connection_whole() {
        let host = EventHost::start(false);
        let mut client = host.client();
        ask(&mut client, 0, SUBSCRIBE);
        assert_eq!(frame(&mut client)["ok"], json!(true));
        let mut asker = client.try_clone().unwrap();
        let asking = thread::spawn(move || {
            for id in 1..=200 {
                ask(&mut asker, id, "ping");
            }
        });
        let bus = Arc::clone(&host.bus);
        let publishing = thread::spawn(move || {
            for value in 1..=200 {
                // Long enough to be written in pieces.
                let text = "x".repeat(10_000);
                bus.publish(Topic::Agents, json!({"value": value, "text": text}));
            }
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        let (mut answered, mut seq, mut value) = (0, 0, 0);
        while answered < 200 || value < 200 {
            assert!(
                Instant::now() < deadline,
                "{answered} answers, value {value}"
            );
            let got = frame(&mut client);
            if got.get("ev").is_some() {
                seq += 1;
                assert_eq!(got["seq"], json!(seq));
                value = got["data"]["value"].as_u64().unwrap();
            } else {
                answered += 1;
                assert_eq!(got["id"], json!(answered));
            }
        }
        asking.join().unwrap();
        publishing.join().unwrap();
    }

    #[test]
    fn neg_a_subscriber_that_does_not_read_is_dropped_and_delays_nobody() {
        let host = EventHost::start(false);
        let mut stuck = host.client();
        ask(&mut stuck, 1, SUBSCRIBE);
        let mut reading = host.client();
        ask(&mut reading, 1, SUBSCRIBE);
        assert_eq!(frame(&mut reading)["ok"], json!(true));
        // `stuck` has to be subscribed too before the first value: its answer's first byte says
        // so. The rest of what it is sent is never read.
        stuck.read_exact(&mut [0_u8; 1]).unwrap();

        let large = |n: u32| json!(format!("{n}{}", "x".repeat(900_000)));
        for n in 0..4 {
            let value = large(n);
            let published = Instant::now();
            host.bus.publish(Topic::Agents, value);
            assert!(published.elapsed() < Duration::from_millis(100));
            let got = frame(&mut reading);
            assert!(published.elapsed() < Duration::from_secs(2), "value {n}");
            assert_eq!(got["data"], large(n));
        }

        host.one_closed();
        // The other one is served as before.
        host.bus.publish(Topic::Agents, json!("after"));
        assert_eq!(frame(&mut reading)["data"], json!("after"));
    }

    #[test]
    fn neg_an_event_read_one_byte_at_a_time_does_not_stretch_the_write_limit() {
        let host = EventHost::start(false);
        let mut client = host.client();
        ask(&mut client, 1, SUBSCRIBE);
        assert_eq!(frame(&mut client)["ok"], json!(true));
        host.bus.publish(Topic::Agents, json!("x".repeat(900_000)));
        // Fast enough that no single wait for room lasts as long as the limit, and too slow to
        // take the whole frame within the test.
        let (stop, stopped) = mpsc::channel::<()>();
        let reader = thread::spawn(move || {
            let mut byte = [0_u8; 1];
            while stopped.recv_timeout(Duration::from_millis(1)) == Err(RecvTimeoutError::Timeout) {
                if !(0..128).all(|_| matches!(client.read(&mut byte), Ok(1))) {
                    break;
                }
            }
        });

        host.one_closed();

        drop(stop);
        reader.join().unwrap();
    }

    #[test]
    fn neg_a_client_that_leaves_ends_its_writer_thread() {
        let host = EventHost::start(true);
        let mut client = host.client();
        ask(&mut client, 1, SUBSCRIBE);
        assert_eq!(frame(&mut client)["ok"], json!(true));
        assert_eq!(frame(&mut client)["seq"], json!(1));

        drop(client);

        // Counted closed only once the writer has been joined.
        host.one_closed();
        assert!(!host.bus.wanted(Topic::Agents));
    }
}
