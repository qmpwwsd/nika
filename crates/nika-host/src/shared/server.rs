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
//! app's two);
//! two connections for an agent and its hooks together; and an idle close for every connection
//! that is not the app's. A client with no slot is told `conflict` `limit`, and one for which
//! there is not even a thread is closed unread.
//!
//! A connection counts against its agent only after an accepted `hello`: a client that sends
//! none, or one that is not accepted, holds an ordinary slot that no agent's count includes. The
//! fix, identity at accept, is E1.4's (owner decision R-27).

use std::collections::HashMap;
use std::convert::Infallible;
use std::io::{self, Read};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::frame::{read_frame, write_frame};
use nika_kernel::ids::AgentId;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{Answer, PROTO_REASON};
use nika_platform::channel::{Accepted, ChannelError, Conn, Listener};
use nika_platform::user::Owner;
use serde_json::{Value, from_slice, json};

use crate::DEFAULT_CONN_IDLE;
use crate::shared::caller::Caller;
use crate::shared::limiter::CallerKey;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, Pipeline, PipelineOutcome, RequestCtx, refusal};

/// How long the accept loop waits after a failure that is not about one client, so a fault that
/// lasts (no descriptors left) does not make it spin.
const ACCEPT_RETRY: Duration = Duration::from_millis(50);

/// How long a client that gets no slot has to send the frame that is answered.
const REFUSAL_WAIT: Duration = Duration::from_secs(2);

/// What the connections of one host may take (S7).
///
/// At most `max_threads` connection threads run, with one exception that keeps the app's slots the
/// app's: the threads that refuse clients are among the `max_threads`, so they can fill the limit
/// while a slot of the app's is free, and the app takes that slot all the same. So at most
/// `max_threads + app_reserved` threads run, 34 with the standard limits. `refusal_wait`
/// (2 seconds) bounds the read of a refusal; the write of its answer has no timeout yet (E1.4,
/// Tasks 7 and 8). So the count is back to `max_threads` once the refusal's read deadline and its
/// write end, and no new refusal starts until there is room under `max_threads` again.
///
/// `per_agent` counts a connection only after its accepted `hello`: a client that sends none, or
/// one that is not accepted, holds an ordinary slot uncounted. Identity at accept, which closes
/// this, is E1.4's (owner decision R-27).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ServerLimits {
    /// Connection threads at once: a client that would need one more is closed unread, unless it
    /// is the app and one of its slots is free.
    pub(crate) max_threads: u32,
    /// How many of those are kept for the desktop app.
    pub(crate) app_reserved: u32,
    /// How many connections one agent and its hooks may have between them.
    pub(crate) per_agent: u32,
    /// How long a connection may send nothing before it is closed, unless its `hello` made it
    /// the app.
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

/// How the slots of the host are held at the moment.
#[derive(Default)]
struct Held {
    /// The app's slots that are taken.
    reserved: u32,
    /// The other slots that are taken.
    ordinary: u32,
    /// Threads that are telling a client that it gets no slot.
    refusing: u32,
    /// How many connections each agent has, its hooks' among them.
    agents: HashMap<AgentId, u32>,
}

/// Counts who holds what, and says what a new connection gets.
struct Slots {
    limits: ServerLimits,
    held: Mutex<Held>,
}

/// What a new connection gets.
enum Admission {
    /// It is served, and holds the slot while it is open.
    Serve(Slot),
    /// There is no slot for it: it is told so, by a thread that holds `slot` meanwhile.
    Refuse { slot: Slot, running: u32, max: u32 },
    /// There is no thread for it: it is closed unread.
    Full,
}

/// Which count a [`Slot`] is part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Reserved,
    Ordinary,
    Refusing,
}

/// One connection's place, given back when it is dropped.
struct Slot {
    slots: Arc<Slots>,
    kind: Kind,
}

/// One connection's place in its agent's count, given back when it is dropped.
struct AgentSlot {
    slots: Arc<Slots>,
    agent: AgentId,
}

impl Slots {
    fn new(limits: ServerLimits) -> Arc<Self> {
        Arc::new(Self {
            limits,
            held: Mutex::new(Held::default()),
        })
    }

    /// The place of a new connection. `is_app` is asked on every accept that is not already full,
    /// that is, unless every thread is taken and the app's slots are held too: then the client is
    /// closed unread, whoever it is.
    ///
    /// The app takes one of its own slots first, also when threads that refuse others have filled
    /// the limit, and an ordinary one when both are taken. Anyone else takes an ordinary one.
    /// With none left the client is refused, and telling it that takes a thread of its own.
    fn admit(self: &Arc<Self>, is_app: impl FnOnce() -> bool) -> Admission {
        // Read the client's program outside the lock. It is read on every accept that is not
        // already full: only a host with every thread and the app's slots taken closes the client
        // without reading it.
        {
            let held = self.lock();
            if self.busy(&held) && held.reserved >= self.limits.app_reserved {
                return Admission::Full;
            }
        }
        let app = is_app();
        let mut held = self.lock();
        let ordinary_max = self
            .limits
            .max_threads
            .saturating_sub(self.limits.app_reserved);
        let kind = if app && held.reserved < self.limits.app_reserved {
            Kind::Reserved
        } else if self.busy(&held) {
            return Admission::Full;
        } else if held.ordinary < ordinary_max {
            Kind::Ordinary
        } else {
            Kind::Refusing
        };
        *held.count(kind) += 1;
        let slot = Slot {
            slots: Arc::clone(self),
            kind,
        };
        if kind == Kind::Refusing {
            let running = held.ordinary;
            Admission::Refuse {
                slot,
                running,
                max: ordinary_max,
            }
        } else {
            Admission::Serve(slot)
        }
    }

    /// Whether every thread is taken.
    fn busy(&self, held: &Held) -> bool {
        held.reserved + held.ordinary + held.refusing >= self.limits.max_threads
    }

    /// A place for one more connection of `agent`; `None` when it has as many as it may.
    fn claim_agent(self: &Arc<Self>, agent: &AgentId) -> Option<AgentSlot> {
        let mut held = self.lock();
        let count = held.agents.get(agent).copied().unwrap_or(0);
        if count >= self.limits.per_agent {
            return None;
        }
        held.agents.insert(agent.clone(), count + 1);
        Some(AgentSlot {
            slots: Arc::clone(self),
            agent: agent.clone(),
        })
    }

    /// The counts. A thread that panicked while it held them leaves them as they were.
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Held {
    /// The count that a slot of `kind` is part of.
    fn count(&mut self, kind: Kind) -> &mut u32 {
        match kind {
            Kind::Reserved => &mut self.reserved,
            Kind::Ordinary => &mut self.ordinary,
            Kind::Refusing => &mut self.refusing,
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut held = self.slots.lock();
        let count = held.count(self.kind);
        *count = count.saturating_sub(1);
    }
}

impl Drop for AgentSlot {
    fn drop(&mut self) {
        let mut held = self.slots.lock();
        if let Some(count) = held.agents.get_mut(&self.agent) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                held.agents.remove(&self.agent);
            }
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

/// Whether the client of the process with this id runs the desktop app: what gives it a reserved
/// slot. It does not make it the app: `hello` decides who a connection is.
pub(crate) type AppCheck = Arc<dyn Fn(u32) -> bool + Send + Sync>;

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

/// A connection refused for the limit: no slot, no thread, or no place left in its agent's count.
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
    refusals: RefusalSink,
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
            refusals: Arc::new(|_| {}),
        }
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

    /// Gives `accepted` a thread when there is one for it: to serve it, or to tell it that it
    /// has no slot. With none it is dropped here, unread.
    fn admit(&self, accepted: Accepted) {
        let pid = accepted.peer.pid;
        match self.slots.admit(|| (self.is_app)(pid)) {
            Admission::Serve(slot) => self.serve_one(accepted, slot),
            Admission::Refuse { slot, running, max } => {
                (self.refusals)(LIMIT_REFUSED);
                let err = too_many_connections(running, max);
                let wait = self.slots.limits.refusal_wait;
                let mut conn = accepted.conn;
                self.on_thread(move || {
                    refuse(&mut conn, err, wait);
                    drop(slot);
                    drop(conn);
                });
            }
            // No thread for it either: the limit is what refuses it, with no answer to give.
            Admission::Full => (self.refusals)(LIMIT_REFUSED),
        }
    }

    /// Serves `accepted`, which holds `slot`, on a thread of its own.
    fn serve_one(&self, accepted: Accepted, slot: Slot) {
        let info = ConnInfo {
            peer_pid: accepted.peer.pid,
            at: accepted.at,
            #[cfg(windows)]
            _process: accepted.process,
        };
        let mut conn = accepted.conn;
        let pipeline = Arc::clone(&self.pipeline);
        let table = Arc::clone(&self.table);
        let stop = Arc::clone(&self.stop);
        let slots = Arc::clone(&self.slots);
        let refusals = Arc::clone(&self.refusals);
        self.on_thread(move || {
            connection(&mut conn, info, &pipeline, &table, &stop, &refusals, &slots);
            // The slot is given back before the client can see the end.
            drop(slot);
            drop(conn);
        });
    }

    /// Runs `work`, which holds one connection, on a thread of its own, and counts it for the
    /// watcher while it lives. A thread that cannot be started drops the connection, which the
    /// client sees as the host closing it.
    fn on_thread(&self, work: impl FnOnce() + Send + 'static) {
        let open = Open::new(Arc::clone(&self.watch));
        let started = thread::Builder::new()
            .name("nika-host-conn".to_owned())
            .spawn(move || {
                work();
                drop(open);
            });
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
/// a `shutdown` that was allowed.
///
/// A frame error ends it, whatever the error: after a short or failed read the stream is in the
/// middle of a frame and is not read on, and a frame over the limit is not answered. A read that
/// waits longer than the idle limit is such an error.
///
/// `refusals` is told of each refusal before the client can see its answer: an answer of
/// `forbidden`, a `hello` of another protocol, and a connection that is over its agent's limit.
fn connection(
    conn: &mut Conn,
    info: ConnInfo,
    pipeline: &Pipeline,
    table: &OpTable,
    stop: &StopHook,
    refusals: &RefusalSink,
    slots: &Arc<Slots>,
) {
    // Every connection may be closed for being quiet until a `hello` makes it the app's. One
    // whose timeout cannot be set is not served.
    if conn
        .set_read_timeout(Some(slots.limits.idle_close))
        .is_err()
    {
        return;
    }
    let mut ctx = RequestCtx::new(info);
    // This connection's place in its agent's count.
    let mut agent_slot = None;
    while let Ok(frame) = read_frame(conn) {
        ctx.begin(frame);
        let (mut answer, mut keep_open) = match pipeline.run(&mut ctx, table) {
            PipelineOutcome::Answer(answer) => (answer, true),
            PipelineOutcome::AnswerAndClose(answer) => (answer, false),
        };
        if ctx.op == Some(OpName::Hello) && matches!(answer, Answer::Ok { .. }) {
            match welcome(conn, ctx.key.as_ref(), slots) {
                Ok(slot) => agent_slot = slot,
                Err(err) => {
                    answer = Answer::Err { id: ctx.id, err };
                    keep_open = false;
                }
            }
        }
        if let Some(refused) = refusal_of(&ctx, &answer, !keep_open) {
            refusals(refused);
        }
        // An answer that ends the connection is sent first; one that cannot be sent ends it too.
        let sent = send(conn, &answer);
        // The host stops after its answer is written, and also when it could not be written: the
        // `shutdown` was allowed.
        if stops_the_host(ctx.op, &answer) {
            stop();
            break;
        }
        if !sent || !keep_open {
            break;
        }
    }
    drop(agent_slot);
}

/// The refusal that the log is told of when the connection of `ctx` is about to get `answer`, and
/// `closes` says whether it ends after it: a request answered `forbidden`, whatever stage said
/// so, a `hello` of another protocol (the stage that refuses it closes the connection) and a
/// `hello` that is accepted but has no place left in its agent's count (which `welcome` turns
/// into the same `conflict` `limit` that a client with no slot gets).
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
        (ErrorCode::Conflict, Some(reason)) if closes && reason == LIMIT_REASON => {
            Some(LIMIT_REFUSED)
        }
        _ => None,
    }
}

/// What an accepted `hello` changes for its connection, which the limits count for `key`: the
/// app's may stay quiet as long as it likes, and an agent's takes a place in that agent's count.
/// An error is what to answer instead of the welcome, and then the connection ends. With no key
/// the pipeline is broken, and the connection is refused (fail closed).
fn welcome(
    conn: &Conn,
    key: Option<&CallerKey>,
    slots: &Arc<Slots>,
) -> Result<Option<AgentSlot>, ErrorBody> {
    match key {
        Some(CallerKey::App) => match conn.set_read_timeout(None) {
            Ok(()) => Ok(None),
            Err(_) => Err(refusal(ErrorCode::Internal)),
        },
        Some(CallerKey::Agent(agent) | CallerKey::Hook(agent)) => {
            let max = slots.limits.per_agent;
            let slot = slots.claim_agent(agent);
            slot.map(Some).ok_or_else(|| too_many_connections(max, max))
        }
        Some(CallerKey::User | CallerKey::Outside) => Ok(None),
        None => Err(refusal(ErrorCode::Internal)),
    }
}

/// Answers the first frame of a client that gets no slot with `err`. The client has
/// `wait` in all to send it.
fn refuse(conn: &mut Conn, err: ErrorBody, wait: Duration) {
    let deadline = Instant::now() + wait;
    let Ok(frame) = read_frame(&mut Until { conn, deadline }) else {
        return;
    };
    let id = request_id(&frame);
    send(conn, &Answer::Err { id, err });
}

/// Reads a connection that has until `deadline` in all, however slowly its bytes come.
struct Until<'a> {
    conn: &'a mut Conn,
    deadline: Instant,
}

impl Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.conn.set_read_timeout(Some(left))?;
        self.conn.read(buf)
    }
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

/// Writes `answer` as one frame; `false` when it could not be written.
fn send(conn: &mut Conn, answer: &Answer) -> bool {
    serde_json::to_vec(answer).is_ok_and(|body| write_frame(conn, &body).is_ok())
}

/// Whether the host has to stop once `answer` to the request `op` is sent: it is the answer that
/// allows a `shutdown`.
fn stops_the_host(op: Option<OpName>, answer: &Answer) -> bool {
    op == Some(OpName::Shutdown) && matches!(answer, Answer::Ok { .. })
}

#[cfg(test)]
mod tests {
    use nika_kernel::error::ErrorCode;
    use nika_platform::channel::Endpoint;
    #[cfg(unix)]
    use nika_platform::private_fs::ensure_private_dir;
    #[cfg(windows)]
    use nika_platform::rand::random_bytes;
    use nika_platform::testing::TempDir;
    #[cfg(unix)]
    use nika_platform::user::current_owner;
    use serde_json::json;

    use super::*;
    use crate::shared::pipeline::refusal;

    /// A connection to a listener of the test's own, for a rule that sets something on it.
    fn a_connection(temp: &TempDir) -> (Listener, Conn) {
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
        let listener = Listener::bind(&endpoint).unwrap();
        let conn = Conn::connect(&endpoint).unwrap();
        (listener, conn)
    }

    #[test]
    fn neg_an_accepted_hello_with_no_caller_key_is_refused_as_internal() {
        let temp = TempDir::new().unwrap();
        let (_listener, conn) = a_connection(&temp);
        let got = welcome(&conn, None, &slots()).map(drop);
        assert_eq!(got, Err(refusal(ErrorCode::Internal)));
    }

    #[test]
    fn pos_a_user_and_an_outside_caller_are_welcomed_without_an_agent_place() {
        let temp = TempDir::new().unwrap();
        let (_listener, conn) = a_connection(&temp);
        for key in [CallerKey::User, CallerKey::Outside] {
            let got = welcome(&conn, Some(&key), &slots());
            assert!(matches!(got, Ok(None)));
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

    /// The slots of a host with the standard limits.
    fn slots() -> Arc<Slots> {
        Slots::new(ServerLimits::default())
    }

    /// Admits `n` connections, all of them the app's or none, and gives the slots of those that
    /// are served.
    fn served(slots: &Arc<Slots>, n: u32, app: bool) -> Vec<Slot> {
        (0..n)
            .filter_map(|_| match slots.admit(|| app) {
                Admission::Serve(slot) => Some(slot),
                Admission::Refuse { .. } | Admission::Full => None,
            })
            .collect()
    }

    fn refused_with(slots: &Arc<Slots>, app: bool) -> Option<(u32, u32)> {
        match slots.admit(|| app) {
            Admission::Refuse { running, max, .. } => Some((running, max)),
            Admission::Serve(_) | Admission::Full => None,
        }
    }

    fn is_full(slots: &Arc<Slots>, app: bool) -> bool {
        matches!(slots.admit(|| app), Admission::Full)
    }

    fn agent(byte: u8) -> AgentId {
        AgentId::from_bytes([byte; 8])
    }

    #[test]
    fn neg_a_client_that_is_not_the_app_cannot_take_more_than_30_slots() {
        let slots = slots();
        let ordinary = served(&slots, 40, false);
        assert_eq!(ordinary.len(), 30);
        assert_eq!(refused_with(&slots, false), Some((30, 30)));
    }

    #[test]
    fn pos_the_app_has_two_slots_of_its_own_and_may_use_others() {
        let slots = slots();
        let ordinary = served(&slots, 30, false);
        let app = served(&slots, 3, true);
        assert_eq!((ordinary.len(), app.len()), (30, 2));
        drop(ordinary);
        assert_eq!(served(&slots, 40, true).len(), 30, "beyond its own two");
    }

    #[test]
    fn neg_the_33rd_connection_gets_no_thread_and_is_not_asked_who_it_is() {
        let slots = slots();
        let _ordinary = served(&slots, 30, false);
        let _app = served(&slots, 2, true);
        assert!(is_full(&slots, false));
        assert!(matches!(
            slots.admit(|| panic!("asked for a full host")),
            Admission::Full
        ));
    }

    #[test]
    fn neg_a_thread_that_refuses_is_one_of_the_32() {
        let slots = slots();
        let _ordinary = served(&slots, 30, false);
        let first = slots.admit(|| false);
        let second = slots.admit(|| false);
        assert!(matches!(first, Admission::Refuse { .. }));
        assert!(matches!(second, Admission::Refuse { .. }));
        assert!(is_full(&slots, false));
        drop(first);
        assert_eq!(refused_with(&slots, false), Some((30, 30)));
    }

    #[test]
    fn pos_the_app_takes_its_slots_while_refusals_fill_the_32() {
        let slots = slots();
        let _ordinary = served(&slots, 30, false);
        let first = slots.admit(|| false);
        let _second = slots.admit(|| false);
        let app = served(&slots, 3, true);
        assert_eq!(app.len(), 2, "its own two, and never a third: 34 threads");
        assert!(is_full(&slots, true));
        drop(first);
        assert!(is_full(&slots, false), "no new refusal above 32");
    }

    #[test]
    fn pos_a_dropped_slot_is_free_again() {
        let slots = slots();
        let mut ordinary = served(&slots, 30, false);
        assert_eq!(served(&slots, 1, false).len(), 0);
        drop(ordinary.pop());
        assert_eq!(served(&slots, 1, false).len(), 1);
    }

    #[test]
    fn neg_an_agent_gets_two_connections_and_no_third() {
        let slots = slots();
        let first = slots.claim_agent(&agent(1));
        let second = slots.claim_agent(&agent(1));
        assert!(first.is_some() && second.is_some());
        assert!(slots.claim_agent(&agent(1)).is_none());
        assert!(slots.claim_agent(&agent(2)).is_some(), "another agent");
        drop(first);
        assert!(slots.claim_agent(&agent(1)).is_some(), "after one closed");
    }

    #[test]
    fn pos_an_agent_with_no_connection_left_is_not_counted() {
        let slots = slots();
        let counted = |slots: &Slots| {
            let held = slots.held.lock().unwrap_or_else(PoisonError::into_inner);
            held.agents.clone()
        };
        let slot = slots.claim_agent(&agent(1));
        assert_eq!(counted(&slots), HashMap::from([(agent(1), 1)]));
        drop(slot);
        assert_eq!(counted(&slots), HashMap::new());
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
}
