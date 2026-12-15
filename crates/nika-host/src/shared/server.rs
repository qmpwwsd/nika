//! The channel server: accepts connections, one thread each, and runs their frames through the
//! pipeline.
//!
//! The server drops a connection whose peer runs as another user before it reads a byte (spec
//! 4.2). It never stops for one client: a failed accept, a client that goes away, a thread that
//! cannot be started or a frame that is cut short each end that one connection only. It sets no
//! read timeout; the connection limits of S7 come with E1.3. It can tell a watcher of each
//! connection that opens and closes, which is what the host's idle clock counts.

use std::convert::Infallible;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nika_kernel::frame::{read_frame, write_frame};
use nika_kernel::proto::Answer;
use nika_platform::channel::{ChannelError, Conn, Listener};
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

/// What a connection thread needs, shared by all of them.
pub(crate) struct Server {
    owner: Owner,
    pipeline: Arc<Pipeline>,
    table: Arc<OpTable>,
    watch: ConnectionWatch,
}

impl Server {
    /// A server for the user `owner` that answers with `table` through `pipeline`.
    pub(crate) fn new(owner: Owner, pipeline: Arc<Pipeline>, table: Arc<OpTable>) -> Self {
        Self {
            owner,
            pipeline,
            table,
            watch: Arc::new(|_| {}),
        }
    }

    /// Tells `watch` of every connection from now on.
    pub(crate) fn watched(mut self, watch: ConnectionWatch) -> Self {
        self.watch = watch;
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
                Ok(accepted) if accepted.peer.owner == self.owner => {
                    self.spawn(accepted.conn, accepted.peer.pid);
                }
                // Another user's connection is dropped here, unread. So is one whose peer's
                // process could not be read: that connection is gone, and the loop goes on.
                Ok(_) | Err(ChannelError::Peer(_)) => {}
                Err(_) => thread::sleep(ACCEPT_RETRY),
            }
        }
    }

    /// Serves `conn` on a thread of its own. A thread that cannot be started drops the
    /// connection, which the client sees as the host closing it.
    fn spawn(&self, conn: Conn, peer_pid: u32) {
        let pipeline = Arc::clone(&self.pipeline);
        let table = Arc::clone(&self.table);
        let open = Open::new(Arc::clone(&self.watch));
        let started = thread::Builder::new()
            .name("nika-host-conn".to_owned())
            .spawn(move || {
                connection(conn, peer_pid, &pipeline, &table);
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

/// Reads frames from `conn` and answers them until the connection ends.
///
/// A frame error ends it, whatever the error: after a short or failed read the stream is in the
/// middle of a frame and is not read on, and a frame over the limit is not answered.
fn connection(mut conn: Conn, peer_pid: u32, pipeline: &Pipeline, table: &OpTable) {
    let mut ctx = RequestCtx::new(ConnInfo { peer_pid });
    while let Ok(frame) = read_frame(&mut conn) {
        ctx.begin(frame);
        let (answer, keep_open) = match pipeline.run(&mut ctx, table) {
            PipelineOutcome::Answer(answer) => (answer, true),
            PipelineOutcome::AnswerAndClose(answer) => (answer, false),
        };
        // An answer that ends the connection is sent first; one that cannot be sent ends it too.
        let sent = send(&mut conn, &answer);
        if !sent || !keep_open {
            break;
        }
    }
}

/// Writes `answer` as one frame; `false` when it could not be written.
fn send(conn: &mut Conn, answer: &Answer) -> bool {
    serde_json::to_vec(answer).is_ok_and(|body| write_frame(conn, &body).is_ok())
}
