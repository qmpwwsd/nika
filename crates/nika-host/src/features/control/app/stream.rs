//! The stream of one view: the viewer's screen goes to the client, and the client's frames are
//! read for a new size and, from an attached terminal, for typed input and `detach`. This thread
//! reads and a second one, the pump, sends.
//!
//! Neither thread outlives the other. A side that ends closes the connection, also on a panic:
//! a send that waits for a client that does not read, and a read that waits for a frame, both
//! return at the close. One case differs: a reading side that ends with a reason for the client
//! (`detached`, `input-blocked`) hands it to the pump, which says it in the `end` frame, and
//! closes when the client has, or after [`END_WAIT`].
//!
//! One exception: a model that hangs in this viewer's own call (`Viewer::next`) keeps the pump,
//! and with it the connection thread, the viewer and its stream place, until the host ends.
//!
//! No byte of the stream is logged.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::stream::{
    Down, END_DETACHED, END_EXITED, END_INPUT_BLOCKED, END_UNAVAILABLE, IN_MAX, Up,
};

use crate::features::sessions::{CHUNK_MAX, EndReason, Next, TermIoError, TermSize, View, Viewer};
use crate::shared::takeover::{Duplex, FrameSink, FrameSource};

/// How often the pump looks whether the reading side has ended.
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// How long a client has to end the view after the `end` frame. On a Windows pipe what the client
/// has not read is lost at the close, so the close waits. It also bounds everything after a
/// reading side that ended with a reason, a send that is stuck included.
const END_WAIT: Duration = Duration::from_secs(2);

/// Streams `viewer`, a view of the kind `view`, over `duplex` until one side ends it. Both
/// threads are done with `viewer` when it returns, so the caller may let it go and give up its
/// size claim.
pub(super) fn run(viewer: &Viewer, view: View, duplex: Duplex) {
    alongside(
        duplex,
        |input| read_client(input, viewer, view),
        |output, ended| pump(viewer, output, ended),
    );
}

/// Runs `sending` on a thread of its own and `reading` on this one, over the two directions of
/// `duplex`. It returns when both have returned.
///
/// The receiver `sending` gets has nothing while `reading` runs, and is disconnected once the
/// reading side is done. When `reading` returns a reason, the receiver gets it first, and the
/// reading side is done when the client has closed, or after [`END_WAIT`].
pub(crate) fn alongside(
    duplex: Duplex,
    reading: impl FnOnce(&mut FrameSource) -> Option<&'static str>,
    sending: impl FnOnce(&mut FrameSink, &Receiver<&'static str>) + Send,
) {
    let Duplex { input, output } = duplex;
    let (ended_tx, ended_rx) = mpsc::channel();
    thread::scope(|scope| {
        let mut reader = Reader {
            input,
            ended: ended_tx,
        };
        let pump = thread::Builder::new()
            .name("nika-host-stream".to_owned())
            .spawn_scoped(scope, move || {
                let mut closing = Closing(output);
                sending(&mut closing.0, &ended_rx);
            });
        // Without a second thread there is no stream; dropping `reader` closes the connection.
        if pump.is_ok()
            && let Some(reason) = reading(&mut reader.input)
        {
            reader.say(reason);
        }
        // Here, or in a panic's unwinding, `reader` closes before the scope joins the pump.
        drop(reader);
    });
}

/// The reading side: it closes the connection when it goes, so that a send returns.
struct Reader {
    input: FrameSource,
    ended: Sender<&'static str>,
}

impl Reader {
    /// Gives the pump `reason` and reads, and drops, what the client still sends until it has
    /// closed, for [`END_WAIT`] at most.
    fn say(&mut self, reason: &'static str) {
        // A pump that has ended needs no reason.
        let _ = self.ended.send(reason);
        // One deadline for the whole wait, the bytes of a frame that trickles in included.
        let deadline = Instant::now() + END_WAIT;
        while self.input.next_by(deadline).is_some() {}
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.input.close();
    }
}

/// The sending side: it closes the connection when it goes, so that a read returns.
struct Closing(FrameSink);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Reads the client's frames until one ends the view or the connection does; gives the reason
/// the client is to be told, if there is one. A `size` frame claims that size. An attached
/// terminal's `in` frame is typed, and its `detach` ends it. Anything else ends the view.
///
/// Nothing here waits for the pace of the sizes: the terminal keeps it, so what follows a size is
/// read at once.
pub(crate) fn read_client(
    input: &mut FrameSource,
    viewer: &Viewer,
    view: View,
) -> Option<&'static str> {
    let attached = view == View::Attach;
    while let Some(frame) = input.next() {
        match serde_json::from_slice(&frame) {
            Ok(Up::Size { cols, rows }) => viewer.resize(TermSize::new(cols, rows)?),
            // The next frame is read only when this one has been taken: input keeps its order.
            Ok(Up::In { data }) if attached && data.len() <= IN_MAX => {
                if viewer.type_from_view(&data) == Err(TermIoError::Full) {
                    return Some(END_INPUT_BLOCKED);
                }
                // A closed terminal has ended, which the pump says.
            }
            Ok(Up::Detach) if attached => return Some(END_DETACHED),
            _ => return None,
        }
    }
    None
}

/// Sends what the viewer shows until the program or the reading side ends.
pub(crate) fn pump(viewer: &Viewer, output: &mut FrameSink, ended: &Receiver<&'static str>) {
    loop {
        match ended.try_recv() {
            Ok(reason) => return say_end(output, reason, ended),
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {}
        }
        let sent = match viewer.next(LOOK_EVERY) {
            Next::Repaint { size, bytes } => {
                let repaint = Down::Repaint {
                    cols: size.cols(),
                    rows: size.rows(),
                };
                output.send(&repaint) && outs(&bytes).all(|frame| output.send(&frame))
            }
            Next::Out(bytes) => outs(&bytes).all(|frame| output.send(&frame)),
            Next::Idle => true,
            Next::End(reason) => return say_end(output, end_reason(reason), ended),
        };
        if !sent {
            return;
        }
    }
}

/// Sends the `end` frame and waits for the reading side to be done, for [`END_WAIT`] at most:
/// the client's close ends it, and a client that stays is closed.
fn say_end(output: &mut FrameSink, reason: &str, ended: &Receiver<&'static str>) {
    let reason = reason.to_owned();
    if output.send(&Down::End { reason }) {
        // A reason that arrives now is not said: one `end` frame is all.
        while ended.recv_timeout(END_WAIT).is_ok() {}
    }
}

/// The `out` frames of `bytes`, none larger than [`CHUNK_MAX`].
fn outs(bytes: &[u8]) -> impl Iterator<Item = Down> {
    bytes.chunks(CHUNK_MAX).map(|chunk| Down::Out {
        data: chunk.to_vec(),
    })
}

/// The reason of an `end` frame.
const fn end_reason(reason: EndReason) -> &'static str {
    match reason {
        EndReason::Exited => END_EXITED,
        EndReason::Unavailable => END_UNAVAILABLE,
    }
}

#[cfg(test)]
mod tests;
