//! The thread that keeps a held call open once its transport worker is free again.
//!
//! A transport worker that has a call for the router waits a short while for the answer
//! ([`Parker::answer`]); most calls are answered at once. A held call is not: the worker hands the
//! call's sink and answer channel to the parker thread and goes back to its socket. The thread
//! polls the parked calls and writes each answer the router sends, so a held call costs one entry
//! in a list and no thread of its own.

use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SendError, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use crate::features::hooks::domain::{HookReply, ReplySink};

/// How long a worker waits for the router's answer before it parks the call.
const REPLY_WAIT: Duration = Duration::from_millis(50);

/// How often the parker thread looks at the calls it keeps. Short enough that a released hold is
/// answered well inside 100 ms on a loaded machine, long enough that a few parked calls cost
/// next to nothing.
const POLL: Duration = Duration::from_millis(10);

/// A call that waits for its answer: the transport's way to write it, and the router's way to send
/// it.
struct Parked {
    sink: Box<dyn ReplySink>,
    answer: Receiver<HookReply>,
}

/// The parker's front: a transport asks it to write the answer of each call. Cloning it gives
/// another front of the same thread, for another transport.
#[derive(Clone)]
pub(crate) struct Parker {
    intake: Sender<Parked>,
}

impl Parker {
    /// Starts the parker thread.
    ///
    /// # Errors
    ///
    /// The OS error when the thread cannot be started.
    pub(crate) fn start() -> io::Result<Self> {
        let (intake, parked) = mpsc::channel();
        thread::Builder::new()
            .name("hook-parker".to_owned())
            .spawn(move || keep(&parked))?;
        Ok(Self { intake })
    }

    /// Writes the answer of a call through `sink`, once the router has given it on `answer`.
    ///
    /// The caller waits up to 50 ms for the answer and writes it itself when it comes. When it does
    /// not (a held call), the pair is parked and the caller is free again; the parker thread
    /// writes the answer later, within one poll (10 ms) of the router sending it. A call whose
    /// router end was dropped with no answer is answered [`HookReply::Empty`], so nothing waits for
    /// ever.
    pub(crate) fn answer(&self, sink: Box<dyn ReplySink>, answer: Receiver<HookReply>) {
        match Self::wait(answer) {
            Ok(reply) => sink.send(reply),
            Err(held) => self.park(sink, held),
        }
    }

    /// The first half of [`answer`](Self::answer), for a transport whose answer is not yet a sink:
    /// waits up to 50 ms for the reply. A call dropped with no answer is [`HookReply::Empty`].
    ///
    /// # Errors
    ///
    /// The receiver back when the call is held: hand it to [`park`](Self::park).
    pub(crate) fn wait(answer: Receiver<HookReply>) -> Result<HookReply, Receiver<HookReply>> {
        match answer.recv_timeout(REPLY_WAIT) {
            Ok(reply) => Ok(reply),
            Err(RecvTimeoutError::Disconnected) => Ok(HookReply::Empty),
            Err(RecvTimeoutError::Timeout) => Err(answer),
        }
    }

    /// Gives a held call to the parker thread, which writes its answer through `sink`.
    pub(crate) fn park(&self, sink: Box<dyn ReplySink>, answer: Receiver<HookReply>) {
        // A thread that is gone cannot keep the call: answer it as dropped.
        if let Err(SendError(lost)) = self.intake.send(Parked { sink, answer }) {
            lost.sink.send(HookReply::Empty);
        }
    }
}

/// The parker thread: takes in parked calls and writes the answer of each when it is there.
///
/// With nothing parked it sleeps until a call comes, so it costs nothing while no call is held. It
/// ends once every [`Parker`] is dropped and the last parked call is answered.
fn keep(intake: &Receiver<Parked>) {
    let mut parked: Vec<Parked> = Vec::new();
    let mut open = true;
    loop {
        if parked.is_empty() {
            match intake.recv() {
                Ok(call) => parked.push(call),
                Err(_) => return,
            }
        } else if open {
            match intake.recv_timeout(POLL) {
                Ok(call) => parked.push(call),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => open = false,
            }
        } else {
            // No new call can come, but the router may still answer the parked ones. A closed
            // channel returns at once, so the pause is made here.
            thread::sleep(POLL);
        }
        parked = answer_ready(parked);
    }
}

/// Writes the answer of every call of `parked` that has one, and gives back the rest.
///
/// A call whose router end was dropped without an answer is written [`HookReply::Empty`].
fn answer_ready(parked: Vec<Parked>) -> Vec<Parked> {
    let mut waiting = Vec::with_capacity(parked.len());
    for call in parked {
        match call.answer.try_recv() {
            Ok(reply) => call.sink.send(reply),
            Err(TryRecvError::Disconnected) => call.sink.send(HookReply::Empty),
            Err(TryRecvError::Empty) => waiting.push(call),
        }
    }
    waiting
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::features::hooks::domain::HookReply;
    use crate::features::hooks::infra::fake::sink;

    /// More than the poll and the wait together, for a test that waits for an answer that is due.
    const DUE: Duration = Duration::from_secs(2);

    #[test]
    fn pos_parker_writes_the_reply_within_100_ms_of_release() {
        let parker = Parker::start().unwrap();
        let (tx, rx) = mpsc::channel();
        let (sink, written) = sink();
        // No reply yet: the worker waits 50 ms and the call is parked.
        parker.answer(sink, rx);
        assert_eq!(written.try_recv().unwrap_err(), TryRecvError::Empty);

        let released = Instant::now();
        tx.send(HookReply::Empty).unwrap();

        let (reply, at) = written.recv_timeout(Duration::from_millis(100)).unwrap();
        assert_eq!(reply, HookReply::Empty);
        assert!(at.duration_since(released) < Duration::from_millis(100));
    }

    #[test]
    fn pos_a_reply_that_is_there_is_written_at_once_and_nothing_is_parked() {
        let parker = Parker::start().unwrap();
        let (tx, rx) = mpsc::channel();
        tx.send(HookReply::Refused("second-hold")).unwrap();
        let (sink, written) = sink();

        parker.answer(sink, rx);

        // Written by the worker itself, before `answer` returned.
        let (reply, _) = written.try_recv().unwrap();
        assert_eq!(reply, HookReply::Refused("second-hold"));
    }

    #[test]
    fn pos_a_reply_that_comes_while_the_worker_waits_is_written() {
        let parker = Parker::start().unwrap();
        let (tx, rx) = mpsc::channel();
        let (sink, written) = sink();
        let late = thread::spawn(move || {
            thread::sleep(Duration::from_millis(10));
            tx.send(HookReply::Empty).unwrap();
        });

        parker.answer(sink, rx);

        // Whether the worker's wait or the parked poll caught it, it is written once.
        let (reply, _) = written.recv_timeout(DUE).unwrap();
        assert_eq!(reply, HookReply::Empty);
        late.join().unwrap();
        assert_eq!(
            written.recv_timeout(Duration::from_millis(150)),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn neg_a_parked_call_with_no_reply_stays_unanswered() {
        let parker = Parker::start().unwrap();
        let (tx, rx) = mpsc::channel::<HookReply>();
        let (sink, written) = sink();
        parker.answer(sink, rx);

        // Several polls pass and the sink is still not used or dropped.
        assert_eq!(
            written.recv_timeout(Duration::from_millis(300)),
            Err(RecvTimeoutError::Timeout)
        );
        drop(tx);
    }

    #[test]
    fn neg_parker_answers_empty_when_the_call_is_dropped() {
        let parker = Parker::start().unwrap();

        // Dropped before the worker waits: answered at once, nothing parked.
        let (tx, rx) = mpsc::channel::<HookReply>();
        drop(tx);
        let (sink_now, written_now) = sink();
        parker.answer(sink_now, rx);
        assert_eq!(written_now.try_recv().unwrap().0, HookReply::Empty);

        // Dropped while parked: the parker answers within its next poll.
        let (tx, rx) = mpsc::channel::<HookReply>();
        let (sink_later, written_later) = sink();
        parker.answer(sink_later, rx);
        assert_eq!(written_later.try_recv().unwrap_err(), TryRecvError::Empty);
        drop(tx);
        let (reply, _) = written_later
            .recv_timeout(Duration::from_millis(150))
            .unwrap();
        assert_eq!(reply, HookReply::Empty);
    }

    #[test]
    fn pos_each_parked_call_gets_its_own_reply_in_any_order() {
        let parker = Parker::start().unwrap();
        let mut calls = Vec::new();
        for _ in 0..3 {
            let (tx, rx) = mpsc::channel();
            let (sink, written) = sink();
            parker.answer(sink, rx);
            calls.push((tx, written));
        }
        let replies = [
            HookReply::Refused("c"),
            HookReply::Empty,
            HookReply::Refused("a"),
        ];

        // Released in reverse; each sink hears only its own.
        for ((tx, _), reply) in calls.iter().zip(replies).rev() {
            tx.send(reply).unwrap();
        }
        for ((_, written), reply) in calls.iter().zip(replies) {
            assert_eq!(written.recv_timeout(DUE).unwrap().0, reply);
        }
    }

    #[test]
    fn pos_parked_calls_are_still_answered_after_every_handle_is_dropped() {
        let parker = Parker::start().unwrap();
        let clone = parker.clone();
        let (tx, rx) = mpsc::channel();
        let (sink_one, written_one) = sink();
        clone.answer(sink_one, rx);
        let (tx_dropped, rx_dropped) = mpsc::channel::<HookReply>();
        let (sink_two, written_two) = sink();
        parker.answer(sink_two, rx_dropped);
        drop(parker);
        drop(clone);

        tx.send(HookReply::Empty).unwrap();
        drop(tx_dropped);

        assert_eq!(written_one.recv_timeout(DUE).unwrap().0, HookReply::Empty);
        assert_eq!(written_two.recv_timeout(DUE).unwrap().0, HookReply::Empty);
    }

    #[test]
    fn neg_a_parker_whose_thread_is_gone_answers_empty_instead_of_losing_the_call() {
        // The intake has no reader: what the thread would have received has nowhere to go.
        let (intake, gone) = mpsc::channel();
        drop(gone);
        let parker = Parker { intake };
        let (_tx, rx) = mpsc::channel::<HookReply>();
        let (sink, written) = sink();

        parker.answer(sink, rx);

        assert_eq!(written.try_recv().unwrap().0, HookReply::Empty);
    }
}
