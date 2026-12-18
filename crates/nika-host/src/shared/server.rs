//! The channel server: accepts connections, one thread each, and runs their frames through the
//! pipeline.
//!
//! The server drops a connection whose peer runs as another user before it reads a byte (spec
//! 4.2). It never stops for one client: a failed accept, a client that goes away, a thread that
//! cannot be started or a frame that is cut short each end that one connection only. It sets no
//! read timeout; the connection limits of S7 come with E1.3. It can tell a watcher of each
//! connection that opens and closes, which is what the host's idle clock counts, and a stop hook
//! once it has answered a `shutdown` that was allowed.

use std::convert::Infallible;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nika_kernel::frame::{read_frame, write_frame};
use nika_kernel::ops::OpName;
use nika_kernel::proto::Answer;
use nika_platform::channel::{Accepted, ChannelError, Conn, Listener};
use nika_platform::user::Owner;

use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, Pipeline, PipelineOutcome, RequestCtx};

/// How long the accept loop waits after a failure that is not about one client, so a fault that
/// lasts (no descriptors left) does not make it spin.
const ACCEPT_RETRY: Duration = Duration::from_millis(50);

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

/// What a connection thread needs, shared by all of them.
pub(crate) struct Server {
    owner: Owner,
    pipeline: Arc<Pipeline>,
    table: Arc<OpTable>,
    watch: ConnectionWatch,
    stop: StopHook,
}

impl Server {
    /// A server for the user `owner` that answers with `table` through `pipeline`.
    pub(crate) fn new(owner: Owner, pipeline: Arc<Pipeline>, table: Arc<OpTable>) -> Self {
        Self {
            owner,
            pipeline,
            table,
            watch: Arc::new(|_| {}),
            stop: Arc::new(|| {}),
        }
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
                Ok(accepted) if accepted.peer.owner == self.owner => self.spawn(accepted),
                // Another user's connection is dropped here, unread. So is one whose peer's
                // process could not be read: that connection is gone, and the loop goes on.
                Ok(_) | Err(ChannelError::Peer(_)) => {}
                Err(_) => thread::sleep(ACCEPT_RETRY),
            }
        }
    }

    /// Serves `accepted` on a thread of its own. A thread that cannot be started drops the
    /// connection, which the client sees as the host closing it.
    fn spawn(&self, accepted: Accepted) {
        let info = ConnInfo {
            peer_pid: accepted.peer.pid,
            at: accepted.at,
            #[cfg(windows)]
            _process: accepted.process,
        };
        let conn = accepted.conn;
        let pipeline = Arc::clone(&self.pipeline);
        let table = Arc::clone(&self.table);
        let stop = Arc::clone(&self.stop);
        let open = Open::new(Arc::clone(&self.watch));
        let started = thread::Builder::new()
            .name("nika-host-conn".to_owned())
            .spawn(move || {
                connection(conn, info, &pipeline, &table, &stop);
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
/// middle of a frame and is not read on, and a frame over the limit is not answered.
fn connection(
    mut conn: Conn,
    info: ConnInfo,
    pipeline: &Pipeline,
    table: &OpTable,
    stop: &StopHook,
) {
    let mut ctx = RequestCtx::new(info);
    while let Ok(frame) = read_frame(&mut conn) {
        ctx.begin(frame);
        let (answer, keep_open) = match pipeline.run(&mut ctx, table) {
            PipelineOutcome::Answer(answer) => (answer, true),
            PipelineOutcome::AnswerAndClose(answer) => (answer, false),
        };
        // An answer that ends the connection is sent first; one that cannot be sent ends it too.
        let sent = send(&mut conn, &answer);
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
    use serde_json::json;

    use super::*;
    use crate::shared::pipeline::refusal;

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
}
