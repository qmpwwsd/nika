//! Taking over a connection: after its OK answer an op keeps the connection, on the connection's
//! own thread, and carries frames of its own over it, both ways.
//!
//! The op takes a [`StreamPlace`] first ([`RequestCtx::stream_place`]), then hands over what is
//! to run ([`RequestCtx::take_over`]). At most [`STREAMS_MAX`] run in the whole host, so that
//! streams never take the threads that hooks and other requests need.
//!
//! [`RequestCtx::stream_place`]: crate::shared::pipeline::RequestCtx::stream_place
//! [`RequestCtx::take_over`]: crate::shared::pipeline::RequestCtx::take_over

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::frame::{FrameError, read_frame};
use nika_platform::channel::{Conn, Until};
use serde::Serialize;

use crate::shared::deadline::send_within;
use crate::shared::pipeline::{ConnInfo, Deferred};

/// How long writing one frame of a stream may take in all. It is long: a terminal that is stopped
/// for a moment (text marked in a Windows console) must not lose its view.
pub(crate) const STREAM_WRITE_LIMIT: Duration = Duration::from_secs(30);

/// How many connections of the whole host may be taken over at once.
pub(crate) const STREAMS_MAX: usize = 16;

/// The count of the host's streams. A clone counts in the same one.
#[derive(Debug, Clone, Default)]
pub(crate) struct Streams(Arc<AtomicUsize>);

impl Streams {
    /// One more stream's place; `None` when [`STREAMS_MAX`] are taken.
    pub(crate) fn claim(&self) -> Option<StreamPlace> {
        let one_more = |taken| (taken < STREAMS_MAX).then_some(taken + 1);
        self.0
            .try_update(Ordering::SeqCst, Ordering::SeqCst, one_more)
            .ok()
            .map(|_| StreamPlace(Arc::clone(&self.0)))
    }
}

/// The place of one stream among the host's, given back when it is dropped.
#[derive(Debug)]
pub(crate) struct StreamPlace(Arc<AtomicUsize>);

impl Drop for StreamPlace {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What runs on a connection once its OK answer is sent.
pub(crate) struct Takeover(Box<dyn FnOnce(Duplex) + Send>);

impl Takeover {
    /// `run`, which holds `place` until it returns, or until this is dropped unrun.
    pub(crate) fn new(place: StreamPlace, run: impl FnOnce(Duplex) + Send + 'static) -> Self {
        Self(Box::new(move |duplex| {
            let _place = place;
            run(duplex);
        }))
    }

    /// Runs it over `conn`, which from here on may stay quiet as long as it likes. A connection
    /// that cannot be set up for that is not run over.
    pub(crate) fn run(self, conn: &Conn) {
        if conn.set_read_timeout(None).is_err() {
            return;
        }
        let (Ok(input), Ok(output)) = (conn.try_clone(), conn.try_clone()) else {
            return;
        };
        let _end = EndOnPanic(conn);
        (self.0)(Duplex {
            input: FrameSource(input),
            output: FrameSink {
                conn: output,
                limit: STREAM_WRITE_LIMIT,
            },
        });
    }
}

/// Shuts the connection down when the thread unwinds out of a take-over: a thread that `run` gave
/// a part of the [`Duplex`] to would otherwise keep a connection that no limit counts any more.
/// A normal return shuts nothing down, as a Windows pipe then loses the frames not yet read.
struct EndOnPanic<'a>(&'a Conn);

impl Drop for EndOnPanic<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            // Already at its end when this fails.
            let _ = self.0.shutdown();
        }
    }
}

/// How a connection is left when the server stops reading requests from it and does not close it.
pub(crate) enum Left {
    /// A request with this `id` is answered later.
    Parked(u32, Deferred),
    /// The connection is taken over. The client stays pinned for as long as it is.
    Taken(Takeover, ConnInfo),
}

/// The two directions of a taken over connection; each may have a thread of its own.
pub(crate) struct Duplex {
    /// What the client sends.
    pub(crate) input: FrameSource,
    /// What goes to the client.
    pub(crate) output: FrameSink,
}

/// The frames that come from the client of a taken over connection.
pub(crate) struct FrameSource(Conn);

impl FrameSource {
    /// Waits for the next frame; `None` once the connection is closed or broken. A frame that
    /// cannot be read closes it, so nothing is read from the middle of one.
    pub(crate) fn next(&mut self) -> Option<Vec<u8>> {
        let frame = read_frame(&mut self.0);
        self.taken(frame)
    }

    /// [`next`](Self::next) that has until `deadline` in all for its frame, however slowly the
    /// bytes come; a frame that is not there by then closes the connection.
    pub(crate) fn next_by(&mut self, deadline: Instant) -> Option<Vec<u8>> {
        let frame = read_frame(&mut Until {
            conn: &mut self.0,
            deadline,
        });
        self.taken(frame)
    }

    fn taken(&self, frame: Result<Vec<u8>, FrameError>) -> Option<Vec<u8>> {
        if frame.is_err() {
            self.close();
        }
        frame.ok()
    }

    /// Ends the connection, for the [`FrameSink`] too: a [`send`](FrameSink::send) that waits
    /// returns. The reading side ends the sending one with it.
    pub(crate) fn close(&self) {
        // Already at its end when this fails.
        let _ = self.0.shutdown();
    }
}

/// Where the frames for the client of a taken over connection go.
pub(crate) struct FrameSink {
    conn: Conn,
    /// How long writing one frame may take.
    limit: Duration,
}

impl FrameSink {
    /// Writes `frame`, within [`STREAM_WRITE_LIMIT`] in all; `false` when the connection is at
    /// its end. A frame that could not be written closes it.
    pub(crate) fn send(&mut self, frame: &impl Serialize) -> bool {
        let sent = send_within(&mut self.conn, self.limit, frame);
        if !sent {
            self.close();
        }
        sent
    }

    /// Ends the connection, for the [`FrameSource`] too: a [`next`](FrameSource::next) that waits
    /// returns. On a Windows pipe the client loses what it has not read yet.
    pub(crate) fn close(&self) {
        // Already at its end when this fails.
        let _ = self.conn.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use nika_kernel::error::{ErrorBody, ErrorCode};
    use nika_kernel::frame::{FrameError, read_frame, write_frame};
    use nika_kernel::ids::AgentId;
    use nika_kernel::ops::OpName;
    use nika_kernel::proto::{Request, Topic};
    use nika_platform::channel::{Conn, Endpoint, Listener};
    #[cfg(unix)]
    use nika_platform::private_fs::ensure_private_dir;
    #[cfg(windows)]
    use nika_platform::rand::random_bytes;
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;
    use serde_json::{Value, json};

    use super::{Duplex, FrameSink, FrameSource};
    use crate::shared::caller::{AcceptedView, ChainResult, PeerFacts};
    use crate::shared::events::EventBus;
    use crate::shared::optable::OpTable;
    use crate::shared::pipeline::{Pipeline, RequestCtx, refusal};
    use crate::shared::server::{Connection, Server, ServerLimits, refuse};
    use crate::shared::stages::Decode;

    /// The longest any wait of these tests takes.
    const BOUND: Duration = Duration::from_secs(5);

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

    /// `ping` answers with `large` bytes of text when it is above 0.
    fn table(large: usize) -> OpTable {
        OpTable::new().with(
            OpName::Ping,
            |_| Ok(()),
            Box::new(move |_| Ok(json!("x".repeat(large)))),
        )
    }

    /// A server running until the test process ends.
    struct Host {
        endpoint: Endpoint,
        connections: Receiver<Connection>,
        _temp: TempDir,
    }

    impl Host {
        /// A host with `limits` that answers with `table`.
        fn start(table: OpTable, limits: ServerLimits) -> Self {
            Self::start_with(table, limits, |server| server)
        }

        /// [`start`](Self::start), with what `set_up` adds to the server.
        fn start_with(
            table: OpTable,
            limits: ServerLimits,
            set_up: impl FnOnce(Server) -> Server,
        ) -> Self {
            let temp = TempDir::new().unwrap();
            let endpoint = an_endpoint(&temp);
            let listener = Listener::bind(&endpoint).unwrap();
            let table = Arc::new(table);
            let pipeline = Arc::new(Pipeline::new(vec![Box::new(Decode::new(table.ops()))]));
            let (seen, connections) = mpsc::channel();
            let server = Server::new(current_owner().unwrap(), pipeline, table)
                .limited(limits)
                .watched(Arc::new(move |connection| {
                    let _ = seen.send(connection);
                }));
            let server = set_up(server);
            thread::spawn(move || server.serve(&listener));
            Self {
                endpoint,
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

    /// One thread for connections, none of them kept for the app.
    fn one_thread() -> ServerLimits {
        ServerLimits {
            max_threads: 1,
            app_reserved: 0,
            per_agent: 8,
            idle_close: Duration::from_secs(60),
            ..ServerLimits::default()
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
    fn neg_a_plain_answer_to_a_client_that_does_not_read_ends_within_the_limit() {
        let host = Host::start(table(900_000), one_thread());
        let mut stuck = host.client();
        ask(&mut stuck, 1, "ping");

        host.one_closed();

        // The one slot is free again.
        let mut next = host.client();
        ask(&mut next, 2, "ping");
        assert_eq!(frame(&mut next)["ok"], json!(true));
    }

    #[test]
    fn neg_a_refused_client_that_does_not_read_frees_its_place() {
        // Two threads of which one is the app's: the second client is refused by a thread.
        let limits = ServerLimits {
            max_threads: 2,
            app_reserved: 1,
            ..one_thread()
        };
        let host = Host::start(table(0), limits);
        let mut served = host.client();
        ask(&mut served, 1, "ping");
        assert_eq!(frame(&mut served)["ok"], json!(true));
        let mut refused = host.client();
        ask(&mut refused, 1, "ping");

        host.one_closed();

        let mut next = host.client();
        ask(&mut next, 3, "ping");
        assert_eq!(frame(&mut next)["err"]["reason"], json!("limit"));
    }

    /// The op the test host takes as "take over": it uses `agent.spawn` as its stand-in.
    const STREAM: &str = "agent.spawn";

    /// The op that takes over and then answers `invalid`: `hook.deliver` as its stand-in.
    const FAILING: &str = "hook.deliver";

    /// The op the test host takes as "subscribe": `status` as its stand-in.
    const SUBSCRIBE: &str = "status";

    /// What a taken over connection runs.
    type Run = Arc<dyn Fn(Duplex) + Send + Sync>;

    fn take(ctx: &RequestCtx, run: &Run) -> Result<Value, ErrorBody> {
        let place = ctx.stream_place()?;
        let run = Arc::clone(run);
        ctx.take_over(place, move |duplex| run(duplex));
        Ok(json!({}))
    }

    /// [`table`] with the three ops above; [`STREAM`] and [`FAILING`] take over with `run`.
    fn streaming(run: impl Fn(Duplex) + Send + Sync + 'static) -> OpTable {
        let run: Run = Arc::new(run);
        let failing = Arc::clone(&run);
        table(0)
            .with(
                OpName::AgentSpawn,
                |_| Ok(()),
                Box::new(move |ctx| take(ctx, &run)),
            )
            .with(
                OpName::HookDeliver,
                |_| Ok(()),
                Box::new(move |ctx| {
                    take(ctx, &failing)?;
                    Err(refusal(ErrorCode::Invalid))
                }),
            )
            .with(
                OpName::Status,
                |_| Ok(()),
                Box::new(|ctx| {
                    let mailbox = ctx.mailbox.as_ref().expect("a server with a bus");
                    mailbox.subscribe(&[Topic::Agents]);
                    Ok(json!({}))
                }),
            )
            .with(
                OpName::Unsubscribe,
                |_| Ok(()),
                Box::new(|ctx| {
                    let mailbox = ctx.mailbox.as_ref().expect("a server with a bus");
                    mailbox.unsubscribe();
                    Ok(json!({}))
                }),
            )
    }

    /// Says hello, then answers each frame with what it got, until the source ends.
    fn echo(mut duplex: Duplex) {
        assert!(duplex.output.send(&json!("hello")));
        while let Some(got) = duplex.input.next() {
            let got: Value = serde_json::from_slice(&got).unwrap();
            if !duplex.output.send(&json!({ "got": got })) {
                return;
            }
        }
    }

    /// Reads until the source ends.
    fn drain(mut duplex: Duplex) {
        while duplex.input.next().is_some() {}
    }

    /// Room for every connection of one test.
    fn roomy() -> ServerLimits {
        ServerLimits {
            per_agent: 64,
            idle_close: Duration::from_secs(60),
            ..ServerLimits::default()
        }
    }

    fn say(conn: &mut Conn, message: &Value) {
        write_frame(conn, &serde_json::to_vec(message).unwrap()).unwrap();
    }

    /// Asks for [`STREAM`] on a new connection, and expects the OK answer.
    fn a_stream(host: &Host) -> Conn {
        let mut client = host.client();
        ask(&mut client, 1, STREAM);
        assert_eq!(frame(&mut client), json!({"id": 1, "ok": true, "data": {}}));
        client
    }

    #[test]
    fn pos_a_taken_over_connection_carries_frames_both_ways() {
        let host = Host::start(streaming(echo), roomy());
        let mut client = a_stream(&host);

        assert_eq!(frame(&mut client), json!("hello"));
        for n in 0..3 {
            say(&mut client, &json!(n));
            assert_eq!(frame(&mut client), json!({ "got": n }));
        }
    }

    #[test]
    fn pos_a_taken_over_connection_is_not_closed_for_being_idle() {
        let limits = ServerLimits {
            idle_close: Duration::from_secs(1),
            ..roomy()
        };
        let host = Host::start(streaming(echo), limits);
        let mut client = a_stream(&host);
        assert_eq!(frame(&mut client), json!("hello"));

        // The silence is what is tested.
        thread::sleep(Duration::from_millis(1_500));

        say(&mut client, &json!("late"));
        assert_eq!(frame(&mut client), json!({"got": "late"}));
    }

    #[test]
    fn neg_a_take_over_with_an_error_answer_never_runs() {
        let (ran, runs) = mpsc::channel::<()>();
        // The one `run` holds the only sender, so a dropped `run` disconnects the channel.
        let ran = Mutex::new(Some(ran));
        let table = table(0).with(
            OpName::HookDeliver,
            |_| Ok(()),
            Box::new(move |ctx| {
                let place = ctx.stream_place()?;
                if let Some(ran) = ran.lock().unwrap().take() {
                    ctx.take_over(place, move |_| ran.send(()).unwrap());
                }
                Err(refusal(ErrorCode::Invalid))
            }),
        );
        let host = Host::start(table, roomy());
        let mut client = host.client();

        ask(&mut client, 1, FAILING);

        assert_eq!(frame(&mut client)["err"]["code"], json!("invalid"));
        assert_eq!(
            runs.recv_timeout(BOUND),
            Err(RecvTimeoutError::Disconnected)
        );
        ask(&mut client, 2, "ping");
        assert_eq!(frame(&mut client)["id"], json!(2));
    }

    #[test]
    fn neg_a_subscribed_connection_cannot_be_taken_over() {
        let bus = EventBus::new();
        let temp = TempDir::new().unwrap();
        let endpoint = an_endpoint(&temp);
        let listener = Listener::bind(&endpoint).unwrap();
        let table = Arc::new(streaming(echo));
        let pipeline = Arc::new(Pipeline::new(vec![Box::new(Decode::new(table.ops()))]));
        let server = Server::new(current_owner().unwrap(), pipeline, table)
            .limited(roomy())
            .events(Arc::clone(&bus));
        thread::spawn(move || server.serve(&listener));
        let mut client = Conn::connect(&endpoint).unwrap();
        client.set_read_timeout(Some(BOUND)).unwrap();
        ask(&mut client, 1, SUBSCRIBE);
        assert_eq!(frame(&mut client)["ok"], json!(true));

        ask(&mut client, 2, STREAM);

        assert_eq!(frame(&mut client)["err"]["code"], json!("unsupported"));
        bus.publish(Topic::Agents, json!("still"));
        assert_eq!(frame(&mut client)["data"], json!("still"));
    }

    /// How many times the race of the event writer and the OK answer is run. Without the writer
    /// ended first, a few of each thousand rounds show an event after that answer.
    const ROUNDS: usize = 2_500;

    #[test]
    fn neg_no_event_follows_the_ok_answer_of_a_take_over() {
        let bus = EventBus::new();
        let events = Arc::clone(&bus);
        let host = Host::start_with(streaming(echo), roomy(), |server| server.events(events));
        let mut strays = 0;
        for _ in 0..ROUNDS {
            let mut client = host.client();
            ask(&mut client, 1, SUBSCRIBE);
            assert_eq!(frame(&mut client)["ok"], json!(true));
            // One write, so that the server has both requests while its writer has the event.
            let mut both = Vec::new();
            for (id, op) in [(2, "unsubscribe"), (3, STREAM)] {
                let request = Request::new(id, op, json!({}));
                write_frame(&mut both, &serde_json::to_vec(&request).unwrap()).unwrap();
            }
            client.write_all(&both).unwrap();
            bus.publish(Topic::Agents, json!("stray"));

            // Before the OK answer an event and the other answer may come, in any order.
            let answer = loop {
                let got = frame(&mut client);
                if got["id"] == json!(3) {
                    break got;
                }
            };
            assert_eq!(answer["ok"], json!(true));
            strays += usize::from(frame(&mut client) != json!("hello"));
            drop(client);
            host.one_closed();
        }
        assert_eq!(strays, 0, "streams that began with an event, of {ROUNDS}");
    }

    #[test]
    fn neg_a_stream_keeps_its_agents_place() {
        let limits = ServerLimits {
            per_agent: 1,
            ..roomy()
        };
        let of_one_agent = |accepted: &AcceptedView| PeerFacts {
            chain: ChainResult::Agent(AgentId::from_bytes([1; 8])),
            ..PeerFacts::unread(accepted.pid, accepted.at)
        };
        let host = Host::start_with(streaming(echo), limits, |server| {
            server.arriving(Arc::new(of_one_agent))
        });
        let mut stream = a_stream(&host);
        // `run` is on its way, so the connection is past everything but the take-over.
        assert_eq!(frame(&mut stream), json!("hello"));

        let mut second = host.client();
        ask(&mut second, 1, "ping");

        assert_eq!(
            frame(&mut second)["err"],
            json!({"code": "conflict", "reason": "limit",
                   "detail": {"scope": "connections", "running": 1, "max": 1}})
        );
    }

    #[test]
    fn neg_a_run_that_panics_ends_the_connection_for_its_other_thread_too() {
        let (ended, end) = mpsc::channel();
        let run = move |duplex: Duplex| {
            let Duplex { mut input, .. } = duplex;
            let ended = ended.clone();
            thread::spawn(move || ended.send(input.next()));
            panic!("the view broke");
        };
        let host = Host::start(streaming(run), roomy());

        // Kept: a client that leaves would end `next` by itself.
        let _client = a_stream(&host);

        assert_eq!(end.recv_timeout(BOUND), Ok(None));
    }

    #[test]
    fn pos_a_run_that_returns_shuts_nothing_down() {
        let (kept, keeps) = mpsc::channel();
        let run = move |duplex: Duplex| kept.send(duplex.output).unwrap();
        let host = Host::start(streaming(run), roomy());
        let mut client = a_stream(&host);
        let mut output: FrameSink = keeps.recv_timeout(BOUND).expect("run gave no sink");
        // The server is done with the connection; the sink is what still holds it.
        host.one_closed();

        assert!(output.send(&json!("last")), "the connection was shut down");
        assert_eq!(frame(&mut client), json!("last"));
    }

    #[test]
    fn pos_the_slot_is_free_after_the_take_over_ends() {
        // One frame of the client ends the stream.
        let once = |mut duplex: Duplex| drop(duplex.input.next());
        let host = Host::start(streaming(once), one_thread());
        let mut client = a_stream(&host);
        let mut early = host.client();
        // No slot and no thread for it: closed unread.
        assert_eq!(read_frame(&mut early), Err(FrameError::Closed));

        say(&mut client, &json!("end"));
        host.one_closed();

        let mut next = host.client();
        ask(&mut next, 2, "ping");
        assert_eq!(frame(&mut next)["ok"], json!(true));
    }

    #[test]
    fn neg_the_seventeenth_stream_is_refused_and_hooks_still_get_in() {
        let host = Host::start(streaming(drain), roomy());
        let mut streams: Vec<Conn> = (0..16).map(|_| a_stream(&host)).collect();

        let mut late = host.client();
        ask(&mut late, 1, STREAM);
        assert_eq!(
            frame(&mut late)["err"],
            json!({"code": "conflict", "reason": "limit",
                   "detail": {"scope": "streams", "max": 16}})
        );
        let mut hook = host.client();
        ask(&mut hook, 1, "ping");
        assert_eq!(frame(&mut hook)["ok"], json!(true));

        drop(streams.pop());
        host.one_closed();
        ask(&mut late, 2, STREAM);
        assert_eq!(frame(&mut late)["ok"], json!(true));
    }

    #[test]
    fn pos_close_ends_a_waiting_source() {
        let (ended, end) = mpsc::channel();
        let run = move |duplex: Duplex| {
            let Duplex { mut input, output } = duplex;
            let ended = ended.clone();
            let waiting = thread::spawn(move || ended.send(input.next()).unwrap());
            // Lets the other thread get into its wait; a close before it ends it all the same.
            thread::sleep(Duration::from_millis(100));
            output.close();
            waiting.join().unwrap();
        };
        let host = Host::start(streaming(run), roomy());

        let _client = a_stream(&host);

        assert_eq!(end.recv_timeout(BOUND), Ok(None));
    }

    #[test]
    fn neg_a_run_that_panics_gives_back_the_slot_and_the_agents_place() {
        let limits = ServerLimits {
            per_agent: 1,
            ..one_thread()
        };
        let host = Host::start(streaming(|_| panic!("the view broke")), limits);
        let mut client = a_stream(&host);

        assert_eq!(read_frame(&mut client), Err(FrameError::Closed));
        host.one_closed();

        // A place still held would be answered `conflict` `limit`.
        let mut next = host.client();
        ask(&mut next, 2, "ping");
        assert_eq!(frame(&mut next)["ok"], json!(true));
    }

    #[test]
    fn neg_a_run_that_panics_gives_back_the_stream_place() {
        let first = AtomicBool::new(true);
        let run = move |duplex: Duplex| {
            assert!(!first.swap(false, Ordering::SeqCst), "the view broke");
            drain(duplex);
        };
        let host = Host::start(streaming(run), roomy());
        let _broken = a_stream(&host);
        host.one_closed();

        // All sixteen places are there again.
        let streams: Vec<Conn> = (0..16).map(|_| a_stream(&host)).collect();
        drop(streams);
    }

    #[test]
    fn pos_a_stream_frame_waits_for_a_client_that_stops_for_a_moment() {
        let large = |duplex: Duplex| {
            let Duplex {
                mut input,
                mut output,
            } = duplex;
            if output.send(&json!("x".repeat(900_000))) {
                drop(input.next());
            }
        };
        let host = Host::start(streaming(large), roomy());
        let mut client = a_stream(&host);

        // Longer than the limit of a plain answer, which is what is tested.
        thread::sleep(Duration::from_millis(2_500));

        assert_eq!(frame(&mut client), json!("x".repeat(900_000)));
    }

    /// The two ends of a connection: the server's, and the client's with a read limit.
    fn a_pair(temp: &TempDir) -> (Conn, Conn) {
        let endpoint = an_endpoint(temp);
        let listener = Listener::bind(&endpoint).unwrap();
        let client = Conn::connect(&endpoint).unwrap();
        client.set_read_timeout(Some(BOUND)).unwrap();
        (listener.accept().unwrap().conn, client)
    }

    /// A refusal of the server is too small to fill a buffer, so this one is made large.
    #[test]
    fn neg_a_refusal_too_large_for_the_buffer_ends_within_the_limit() {
        let temp = TempDir::new().unwrap();
        let (mut server, mut client) = a_pair(&temp);
        ask(&mut client, 1, "ping");
        let err = ErrorBody {
            detail: Some(json!("x".repeat(900_000))),
            ..refusal(ErrorCode::Conflict)
        };
        let (done, ended) = mpsc::channel();
        thread::spawn(move || {
            refuse(&mut server, err, BOUND);
            let _ = done.send(());
        });

        assert_eq!(ended.recv_timeout(BOUND), Ok(()));
    }

    #[test]
    fn neg_a_stream_frame_cut_by_its_limit_ends_the_stream() {
        let temp = TempDir::new().unwrap();
        let (server, mut client) = a_pair(&temp);
        let mut input = FrameSource(server.try_clone().unwrap());
        let mut output = FrameSink {
            conn: server,
            limit: Duration::from_millis(200),
        };

        assert!(!output.send(&json!("x".repeat(900_000))));

        assert!(!output.send(&json!("after")), "written after a cut frame");
        assert_eq!(input.next(), None);
        assert!(read_frame(&mut client).is_err(), "the cut frame came whole");
        assert_eq!(read_frame(&mut client), Err(FrameError::Closed));
    }

    #[test]
    fn neg_a_broken_frame_of_the_client_ends_the_stream() {
        let temp = TempDir::new().unwrap();
        let (server, mut client) = a_pair(&temp);
        let mut input = FrameSource(server.try_clone().unwrap());
        let mut output = FrameSink {
            conn: server,
            limit: BOUND,
        };
        // A header over the frame limit, and bytes that would read as a frame after it.
        client
            .write_all(&[0xff, 0xff, 0xff, 0xff, 0, 0, 0, 2, b'{', b'}'])
            .unwrap();

        assert_eq!(input.next(), None);

        assert_eq!(input.next(), None, "read on after a broken frame");
        assert!(!output.send(&json!("after")));
    }
}
