//! A connection to the host: how it is greeted, how a request is asked on it, and the thread
//! that reads what the host sends.

use std::sync::Weak;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::client::{ClientError, HostClient};
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::{FrameError, read_frame, write_frame};
use nika_kernel::ops::OpName;
use nika_kernel::proto::{Answer, ClientKind, Event, HelloArgs, PROTO, Proto, Request};
use nika_platform::channel::{Conn, ConnectError, Until};
use serde_json::{Value, json};

use super::live::LiveLink;
use super::road::{Road, RoadError};
use super::state::PageEvent;
use crate::commands::{HOST_LIMIT, TIMEOUT_REASON, refusal};

/// Why a try to reach the host made no link.
pub(super) enum Miss {
    /// Offline, with the page's word for it.
    Offline(&'static str),
    /// A host of another protocol major, and its live agents.
    Mismatch { host: Proto, agents: u32 },
}

/// Why a request got no data.
pub(super) enum Failed {
    /// The host's own refusal: the connection is in step.
    Refused(ErrorBody),
    /// The connection is gone or out of step.
    Broken(ErrorBody),
}

/// How long a host has to answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);

/// How long the writing of a request may take, in all.
const WRITE_LIMIT: Duration = Duration::from_secs(10);

/// How long a host that was told to shut down has to end.
const END_WAIT: Duration = Duration::from_secs(5);

/// How long an operation waits for its connection.
const TAKE_WAIT: Duration = Duration::from_secs(9);

// An operation that is still sent is written, and answered, before the page stops waiting for it.
const _: () = assert!(
    TAKE_WAIT.as_secs() + WRITE_LIMIT.as_secs() + ANSWER_LIMIT.as_secs() < HOST_LIMIT.as_secs()
);

/// The time limits of a link.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// How long the host has to answer.
    pub(super) answer: Duration,
    /// How long the writing of a request may take, in all.
    pub(super) write: Duration,
    /// How long an operation waits for its connection.
    pub(super) take: Duration,
    /// How long a host that was told to shut down has to end.
    pub(super) end: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            answer: ANSWER_LIMIT,
            write: WRITE_LIMIT,
            take: TAKE_WAIT,
            end: END_WAIT,
        }
    }
}

/// The word for a connection that ended, or that did not greet in time.
const CLOSED: &str = "closed";

pub(super) fn closed() -> ErrorBody {
    refusal(ErrorCode::Unavailable, Some(CLOSED))
}

fn internal() -> ErrorBody {
    refusal(ErrorCode::Internal, None)
}

/// A connection that failed while it was made. macOS refuses a time limit on a connection the
/// peer has closed, so that counts too.
fn lost<E>(_cause: E) -> Miss {
    Miss::Offline(CLOSED)
}

/// A connection that has said hello.
pub(super) struct Greeted {
    client: HostClient<Conn>,
    /// A clone of the connection, which ends it from another thread.
    closer: Conn,
}

impl Greeted {
    /// Asks on the connection as `hello` left it: each read has the time limit.
    pub(super) fn call(&mut self, op: OpName, args: Value) -> Result<Value, ClientError> {
        self.client.call(op, args)
    }
}

/// Connects over `road`, where the server is checked before the first byte, and says hello as
/// `proto`. The host has `limit` to answer.
pub(super) fn greet(
    road: &dyn Road,
    start: bool,
    proto: Proto,
    limit: Duration,
) -> Result<Greeted, Miss> {
    let conn = road
        .connect(start)
        .map_err(|error| Miss::Offline(error.reason()))?;
    let closer = conn.try_clone().map_err(lost)?;
    conn.set_read_timeout(Some(limit)).map_err(lost)?;
    conn.set_write_timeout(Some(limit.min(WRITE_LIMIT)))
        .map_err(lost)?;
    let mut client = HostClient::new(conn);
    let hello = HelloArgs {
        proto,
        client: ClientKind::App,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        agent_token: None,
    };
    match client.hello(&hello) {
        Ok(_) => Ok(Greeted { client, closer }),
        Err(ClientError::ProtoMismatch { host, agents }) => Err(Miss::Mismatch { host, agents }),
        Err(error) => Err(lost(error)),
    }
}

/// Tells a host of protocol `old` to end, with its agents, and waits for it. An error is the
/// page's word for why it could not be told.
pub(super) fn end_old_host(
    road: &dyn Road,
    old: Proto,
    limit: Duration,
    wait: Duration,
) -> Result<(), &'static str> {
    // It may have ended since it was found.
    if let Err(error) = road.connect(false).map(drop) {
        return match error {
            RoadError::Connect(ConnectError::NotRunning) => Ok(()),
            other => Err(other.reason()),
        };
    }
    if let Ok(mut host) = greet(road, false, old, limit) {
        // It may end before it answers. What counts is that it is gone, seen below.
        let _ = host.call(OpName::Shutdown, json!({ "end_agents": true }));
    }
    // Gone, or a new one already answers. A host that is ending can give any other word for a
    // moment, so those are looked at again.
    let since = Instant::now();
    loop {
        let left = wait.saturating_sub(since.elapsed());
        if left.is_zero() {
            break;
        }
        match greet(road, false, PROTO, limit.min(left)) {
            Ok(_) | Err(Miss::Offline("not-running")) => break,
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
    Ok(())
}

/// The asking half of a connection. Its answers come from the [`Reading`] half.
pub(super) struct Side {
    conn: Conn,
    /// `None` says that the host sent what cannot be read.
    answers: Receiver<Option<Answer>>,
    next_id: u32,
}

/// The reading half of a connection, for a thread of its own.
pub(super) struct Reading {
    conn: Conn,
    answers: SyncSender<Option<Answer>>,
    /// Whether the host's events on this connection go to the page.
    events: bool,
}

/// A greeted connection, split: from here on a read waits without a limit, and the one who asks
/// waits with one.
pub(super) fn split(greeted: Greeted, events: bool) -> Result<(Side, Reading, Conn), Miss> {
    let conn = greeted.client.into_stream();
    conn.set_read_timeout(None).map_err(lost)?;
    let reader = conn.try_clone().map_err(lost)?;
    let (tx, answers) = mpsc::sync_channel(1);
    let side = Side {
        conn,
        answers,
        // `hello` was request 1.
        next_id: 2,
    };
    let reading = Reading {
        conn: reader,
        answers: tx,
        events,
    };
    Ok((side, reading, greeted.closer))
}

impl Side {
    /// Sends `op` and waits for its answer: the writing of the request and the wait each have
    /// their time in `limits`.
    pub(super) fn ask(
        &mut self,
        op: OpName,
        args: Value,
        limits: &Limits,
    ) -> Result<Value, Failed> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).unwrap_or(1);
        let request = serde_json::to_vec(&Request::new(id, op.as_str(), args))
            .map_err(|_| Failed::Broken(internal()))?;
        // In all: a limit of one write would start again with each piece the host takes.
        let mut limited = Until {
            conn: &mut self.conn,
            deadline: Instant::now() + limits.write,
        };
        write_frame(&mut limited, &request).map_err(|error| match error {
            // Refused before a byte was written: the connection is still in step.
            FrameError::TooLarge(_) => Failed::Refused(internal()),
            _ => Failed::Broken(closed()),
        })?;
        match self.answers.recv_timeout(limits.answer) {
            Ok(Some(Answer::Ok { id: of, data })) if of == id => Ok(data),
            Ok(Some(Answer::Err { id: of, err })) if of == id => Err(Failed::Refused(err)),
            Ok(_) => Err(Failed::Broken(internal())),
            Err(RecvTimeoutError::Timeout) => Err(Failed::Broken(refusal(
                ErrorCode::Unavailable,
                Some(TIMEOUT_REASON),
            ))),
            Err(RecvTimeoutError::Disconnected) => Err(Failed::Broken(closed())),
        }
    }
}

/// What a frame of the host holds. `None` when it cannot be read.
enum Said {
    Event(Event),
    Answer(Answer),
}

fn said(frame: &[u8]) -> Option<Said> {
    let value: Value = serde_json::from_slice(frame).ok()?;
    if value.get("ev").is_some() {
        serde_json::from_value(value).ok().map(Said::Event)
    } else {
        serde_json::from_value(value).ok().map(Said::Answer)
    }
}

impl Reading {
    /// Reads until the connection ends, then tells `link` that the pair `number` has ended.
    pub(super) fn run(mut self, number: u64, link: &Weak<LiveLink>) {
        loop {
            let frame = match read_frame(&mut self.conn) {
                Ok(frame) => frame,
                Err(FrameError::TooLarge(_)) => break self.garbled(),
                Err(_) => break,
            };
            match said(&frame) {
                Some(Said::Event(Event { ev, seq, data })) if self.events => {
                    let Some(link) = link.upgrade() else { return };
                    link.deliver(number, PageEvent { ev, seq, data });
                }
                Some(Said::Event(_)) => {}
                // One request at a time: a second answer has nobody waiting for it.
                Some(Said::Answer(answer)) => {
                    if self.answers.try_send(Some(answer)).is_err() {
                        break;
                    }
                }
                None => break self.garbled(),
            }
        }
        if let Some(link) = link.upgrade() {
            link.ended(number);
        }
    }

    /// Tells the one who asks that the host sent what cannot be read.
    fn garbled(&self) {
        // Nobody may be asking.
        let _ = self.answers.try_send(None);
    }
}
