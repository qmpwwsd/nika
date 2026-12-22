//! The channel the transports send their calls into.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::features::hooks::domain::{HookCall, HookIngress};

/// The router's end of the channel that every transport sends its calls into.
pub(crate) struct ChannelIngress {
    rx: Receiver<HookCall>,
    /// A sender of its own, so that the channel is never closed while this end lives: the router
    /// waits for calls as long as it runs, however many transports have gone.
    _open: Sender<HookCall>,
}

impl ChannelIngress {
    /// The router's end, and the sender each transport takes a clone of.
    pub(crate) fn new() -> (Self, Sender<HookCall>) {
        let (tx, rx) = mpsc::channel();
        let ingress = Self {
            rx,
            _open: tx.clone(),
        };
        (ingress, tx)
    }
}

impl HookIngress for ChannelIngress {
    fn next(&self) -> HookCall {
        loop {
            if let Ok(call) = self.rx.recv() {
                return call;
            }
            // Not reached while `_open` lives. If it ever is, wait here rather than spin on a
            // closed channel: there is no call to give and none can come.
            thread::park();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, TryRecvError};
    use std::thread;
    use std::time::Duration;

    use nika_kernel::ids::AgentId;
    use serde_json::json;

    use super::*;
    use crate::features::hooks::domain::{HookCall, HookIngress, HookReply};

    fn call(n: u8, event: &'static str) -> (HookCall, mpsc::Receiver<HookReply>) {
        let (reply, answer) = mpsc::channel();
        let call = HookCall {
            agent: AgentId::from_bytes([n; 8]),
            event,
            body: json!({"hook_event_name": event}),
            reply,
        };
        (call, answer)
    }

    #[test]
    fn pos_calls_come_out_in_the_order_the_transports_sent_them() {
        let (ingress, tx) = ChannelIngress::new();
        let other = tx.clone();
        let (first, _) = call(1, "Stop");
        let (second, _) = call(2, "PreToolUse");
        let (third, _) = call(3, "UserPromptSubmit");
        tx.send(first).unwrap();
        other.send(second).unwrap();
        tx.send(third).unwrap();

        let got: Vec<(AgentId, &str)> = (0..3)
            .map(|_| {
                let call = ingress.next();
                (call.agent, call.event)
            })
            .collect();

        let id = |n: u8| AgentId::from_bytes([n; 8]);
        assert_eq!(
            got,
            [
                (id(1), "Stop"),
                (id(2), "PreToolUse"),
                (id(3), "UserPromptSubmit")
            ]
        );
    }

    #[test]
    fn pos_next_waits_for_a_call_and_hands_over_its_reply_channel() {
        let (ingress, tx) = ChannelIngress::new();
        let (sent, answer) = call(1, "Stop");

        let got = thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(20));
                tx.send(sent).unwrap();
            });
            ingress.next()
        });

        got.reply.send(HookReply::Empty).unwrap();
        assert_eq!(answer.try_recv(), Ok(HookReply::Empty));
    }

    #[test]
    fn neg_the_channel_stays_open_when_every_transport_has_gone() {
        let (ingress, tx) = ChannelIngress::new();
        let other = tx.clone();
        drop(tx);
        drop(other);

        // With no sender but its own, a receiver would read `Disconnected` and `next` would have
        // nothing to wait for.
        assert!(matches!(ingress.rx.try_recv(), Err(TryRecvError::Empty)));
    }
}
