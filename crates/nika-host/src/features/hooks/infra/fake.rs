//! [`ChannelSink`]: a transport's reply sink that tells a test what it was given, and when.
//! Built for tests only.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use crate::features::hooks::domain::{HookReply, ReplySink};

/// A sink that passes each answer, with the moment it was written, to the test that holds the
/// other end.
pub(crate) struct ChannelSink(Sender<(HookReply, Instant)>);

impl ReplySink for ChannelSink {
    fn send(self: Box<Self>, reply: HookReply) {
        // The test may have stopped listening; nobody is left to tell.
        let _ = self.0.send((reply, Instant::now()));
    }
}

/// A sink and the receiver that shows what the sink wrote. The receiver ends (`Disconnected`)
/// once the sink was used or dropped.
pub(crate) fn sink() -> (Box<dyn ReplySink>, Receiver<(HookReply, Instant)>) {
    let (tx, rx) = mpsc::channel();
    (Box::new(ChannelSink(tx)), rx)
}
