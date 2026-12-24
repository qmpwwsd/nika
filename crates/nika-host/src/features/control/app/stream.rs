//! The stream of one view: the viewer's screen goes to the client, and the client's frames are
//! read for a new size. This thread reads and a second one, the pump, sends.
//!
//! Neither thread outlives the other. A side that ends closes the connection, also on a panic:
//! a send that waits for a client that does not read, and a read that waits for a frame, both
//! return at the close.
//!
//! One exception: a model that hangs in this viewer's own call (`Viewer::next`) keeps the pump,
//! and with it the connection thread, the viewer and its stream place, until the host ends.
//!
//! No byte of the stream is logged.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use std::thread;
use std::time::{Duration, Instant};

use nika_kernel::stream::{Down, END_EXITED, END_UNAVAILABLE, Up};

use crate::features::sessions::{CHUNK_MAX, EndReason, Next, TermSize, Viewer};
use crate::shared::takeover::{Duplex, FrameSink, FrameSource};

/// How often the pump looks whether the reading side has ended.
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// How long a client has to end the view after the `end` frame. On a Windows pipe what the client
/// has not read is lost at the close, so the close waits.
const END_WAIT: Duration = Duration::from_secs(2);

/// The least time from an applied `size` frame to one of another size.
const SIZE_EVERY: Duration = Duration::from_millis(50);

/// Streams `viewer` over `duplex` until one side ends it. Both threads are done with `viewer`
/// when it returns, so the caller may let it go and give up its size claim.
pub(super) fn run(viewer: &Viewer, duplex: Duplex) {
    alongside(
        duplex,
        |input| read(input, viewer),
        |output, ended| pump(viewer, output, ended),
    );
}

/// Runs `sending` on a thread of its own and `reading` on this one, over the two directions of
/// `duplex`. It returns when both have returned.
///
/// The receiver `sending` gets has nothing while `reading` runs, and is disconnected once it has
/// ended.
pub(crate) fn alongside(
    duplex: Duplex,
    reading: impl FnOnce(&mut FrameSource),
    sending: impl FnOnce(&mut FrameSink, &Receiver<()>) + Send,
) {
    let Duplex { input, output } = duplex;
    let (ended_tx, ended_rx) = mpsc::channel();
    thread::scope(|scope| {
        let mut reader = Reader {
            input,
            _ended: ended_tx,
        };
        let pump = thread::Builder::new()
            .name("nika-host-stream".to_owned())
            .spawn_scoped(scope, move || {
                let mut closing = Closing(output);
                sending(&mut closing.0, &ended_rx);
            });
        // Without a second thread there is no stream; dropping `reader` closes the connection.
        if pump.is_ok() {
            reading(&mut reader.input);
        }
        // Here, or in a panic's unwinding, `reader` closes before the scope joins the pump.
        drop(reader);
    });
}

/// The reading side: it closes the connection when it goes, so that a send returns.
struct Reader {
    input: FrameSource,
    _ended: Sender<()>,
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

/// Reads the client's frames. A `size` frame claims that size; anything else ends the view.
///
/// A size equal to the last one applied here claims at once: another view may have set its own in
/// between. It must not wait, because it causes no repaint: on a quiet agent no send would fail,
/// and a view whose client has left would last as long as the waits for its queued frames.
fn read(input: &mut FrameSource, viewer: &Viewer) {
    let mut applied: Option<(TermSize, Instant)> = None;
    while let Some(frame) = input.next() {
        let Ok(Up::Size { cols, rows }) = serde_json::from_slice(&frame) else {
            return;
        };
        let Some(size) = TermSize::new(cols, rows) else {
            return;
        };
        let other = applied.filter(|&(last, _)| last != size);
        if let Some(wait) = other.and_then(|(_, at)| SIZE_EVERY.checked_sub(at.elapsed())) {
            thread::sleep(wait);
        }
        viewer.resize(size);
        applied = Some((size, Instant::now()));
    }
}

/// Sends what the viewer shows until the program or the reading side ends.
fn pump(viewer: &Viewer, output: &mut FrameSink, ended: &Receiver<()>) {
    while ended.try_recv() == Err(TryRecvError::Empty) {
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
            Next::End(reason) => {
                let reason = end_reason(reason).to_owned();
                if output.send(&Down::End { reason }) {
                    // The client's close disconnects `ended`; a client that stays is closed.
                    let _ = ended.recv_timeout(END_WAIT);
                }
                return;
            }
        };
        if !sent {
            return;
        }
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
