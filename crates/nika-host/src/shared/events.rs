//! The event bus: what the host pushes to the connections that subscribed.
//!
//! [`EventBus::publish`] only stores a value and wakes; it never writes, so no reader can hold up
//! whoever publishes. Each connection has a [`Mailbox`] with one slot per topic: a newer value
//! replaces one not taken yet, so a slow reader is behind by one value and never more, and a
//! value equal to the last one taken is not sent again.
//!
//! Two kinds of lock: the bus's list of mailboxes, and the state of each mailbox. Who holds both
//! took the list first. No thread holds either across a write.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use nika_kernel::proto::{Event, Topic};
use serde_json::Value;

/// One topic of one mailbox.
#[derive(Default)]
struct Slot {
    subscribed: bool,
    /// Waiting to be taken.
    pending: Option<Arc<Value>>,
    /// The last value taken: what the client has.
    taken: Option<Arc<Value>>,
}

#[derive(Default)]
struct State {
    /// One per topic, at the topic's place in [`Topic::ALL`].
    slots: [Slot; Topic::ALL.len()],
    /// The number of the last event taken.
    seq: u64,
    closed: bool,
}

impl State {
    fn wants(&self, topic: Topic) -> bool {
        !self.closed && self.slots[topic as usize].subscribed
    }

    /// Takes what is waiting, each with the number of its event.
    fn take(&mut self) -> Vec<(Topic, u64, Arc<Value>)> {
        let mut taken = Vec::new();
        for topic in Topic::ALL {
            let slot = &mut self.slots[topic as usize];
            let Some(value) = slot.pending.take() else {
                continue;
            };
            slot.taken = Some(Arc::clone(&value));
            self.seq += 1;
            taken.push((topic, self.seq, value));
        }
        taken
    }
}

/// What the bus and a [`Mailbox`] share.
#[derive(Default)]
struct Post {
    state: Mutex<State>,
    /// Signalled when a value is waiting or the mailbox is closed.
    ready: Condvar,
}

impl Post {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn offer(&self, topic: Topic, value: &Arc<Value>) {
        let mut state = self.state();
        if !state.wants(topic) {
            return;
        }
        let slot = &mut state.slots[topic as usize];
        // Back to what the client has: a value still waiting is out of date.
        if slot.taken.as_ref() == Some(value) {
            slot.pending = None;
        } else {
            slot.pending = Some(Arc::clone(value));
            self.ready.notify_all();
        }
    }
}

/// Hands each published value to the mailboxes that asked for its topic.
#[derive(Default)]
pub(crate) struct EventBus {
    posts: Mutex<Vec<Arc<Post>>>,
    /// Signalled when a mailbox changes what it is subscribed to.
    subscribed: Condvar,
}

impl EventBus {
    /// A bus with no mailbox.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 10 of E3.1 makes the host's bus")
    )]
    pub(crate) fn new() -> Arc<Self> {
        Arc::default()
    }

    /// A new mailbox, subscribed to nothing. It leaves the bus when it is dropped.
    pub(crate) fn mailbox(self: &Arc<Self>) -> Arc<Mailbox> {
        let post = Arc::new(Post::default());
        self.posts().push(Arc::clone(&post));
        Arc::new(Mailbox {
            bus: Arc::clone(self),
            post,
        })
    }

    /// Stores `data` for every mailbox subscribed to `topic`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 10 of E3.1 publishes the agents")
    )]
    pub(crate) fn publish(&self, topic: Topic, data: Value) {
        let data = Arc::new(data);
        for post in self.posts().iter() {
            post.offer(topic, &data);
        }
    }

    /// Whether an open mailbox is subscribed to `topic`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 10 of E3.1 reads nothing while unwanted")
    )]
    pub(crate) fn wanted(&self, topic: Topic) -> bool {
        any_wants(&self.posts(), topic)
    }

    /// Waits until `topic` is wanted, for `limit` at most, and says whether it is. It returns at
    /// once when it already is.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 10 of E3.1 parks its ticker here")
    )]
    pub(crate) fn wait_wanted(&self, topic: Topic, limit: Duration) -> bool {
        let (posts, _) = self
            .subscribed
            .wait_timeout_while(self.posts(), limit, |posts| !any_wants(posts, topic))
            .unwrap_or_else(PoisonError::into_inner);
        any_wants(&posts, topic)
    }

    fn posts(&self) -> MutexGuard<'_, Vec<Arc<Post>>> {
        self.posts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn any_wants(posts: &[Arc<Post>], topic: Topic) -> bool {
    posts.iter().any(|post| post.state().wants(topic))
}

/// The values waiting for one connection.
pub(crate) struct Mailbox {
    bus: Arc<EventBus>,
    post: Arc<Post>,
}

impl Mailbox {
    /// Makes `topics` what this mailbox is subscribed to. One it was not subscribed to before
    /// gets the next value published, even one an earlier subscription had taken.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 10 of E3.1 serves the op `subscribe`")
    )]
    pub(crate) fn subscribe(&self, topics: &[Topic]) {
        {
            let mut state = self.post.state();
            for topic in Topic::ALL {
                let subscribed = topics.contains(&topic);
                let slot = &mut state.slots[topic as usize];
                if slot.subscribed != subscribed {
                    *slot = Slot {
                        subscribed,
                        ..Slot::default()
                    };
                }
            }
        }
        // Taken after the state is free, so that the order of the two locks holds; taken at all,
        // so that a waiter cannot miss the signal between its check and its wait.
        let posts = self.bus.posts();
        self.bus.subscribed.notify_all();
        drop(posts);
    }

    /// Subscribes to nothing.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 10 of E3.1 serves the op `unsubscribe`")
    )]
    pub(crate) fn unsubscribe(&self) {
        self.subscribe(&[]);
    }

    /// Waits for events and takes them; `None` once the mailbox is closed.
    pub(crate) fn next(&self) -> Option<Vec<Event>> {
        let taken = {
            let mut state = self.post.state();
            loop {
                if state.closed {
                    return None;
                }
                let taken = state.take();
                if !taken.is_empty() {
                    break taken;
                }
                state = self
                    .post
                    .ready
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        // Copied out with the lock free: a value can be large.
        let events = taken.into_iter().map(|(topic, seq, value)| Event {
            ev: topic.name().to_owned(),
            seq,
            data: Value::clone(&value),
        });
        Some(events.collect())
    }

    /// Ends [`next`](Self::next), and the mailbox gets nothing more.
    pub(crate) fn close(&self) {
        self.post.state().closed = true;
        self.post.ready.notify_all();
    }

    /// Whether it is open and subscribed to anything.
    pub(crate) fn is_wanted(&self) -> bool {
        let state = self.post.state();
        Topic::ALL.into_iter().any(|topic| state.wants(topic))
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        self.bus
            .posts()
            .retain(|post| !Arc::ptr_eq(post, &self.post));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::{self, Receiver};
    use std::thread;
    use std::time::Duration;

    use nika_kernel::proto::{Event, Topic};
    use serde_json::json;

    use super::*;

    const BOUND: Duration = Duration::from_secs(5);
    const WAITS: Duration = Duration::from_millis(200);

    fn subscriber(bus: &Arc<EventBus>) -> Arc<Mailbox> {
        let mailbox = bus.mailbox();
        mailbox.subscribe(&[Topic::Agents]);
        mailbox
    }

    /// What `next` gives, on a thread of its own, so that a wait cannot hang the test.
    fn taking(mailbox: &Arc<Mailbox>) -> Receiver<Option<Vec<Event>>> {
        let mailbox = Arc::clone(mailbox);
        let (done, events) = mpsc::channel();
        thread::spawn(move || {
            let _ = done.send(mailbox.next());
        });
        events
    }

    fn take(mailbox: &Arc<Mailbox>) -> Option<Vec<Event>> {
        taking(mailbox).recv_timeout(BOUND).expect("nothing came")
    }

    fn event(seq: u64, data: serde_json::Value) -> Event {
        Event {
            ev: "agents".to_owned(),
            seq,
            data,
        }
    }

    #[test]
    fn pos_a_newer_value_replaces_one_that_was_not_taken() {
        let bus = EventBus::new();
        let mailbox = subscriber(&bus);
        for value in 1..=3 {
            bus.publish(Topic::Agents, json!(value));
        }
        assert_eq!(take(&mailbox), Some(vec![event(1, json!(3))]));
    }

    #[test]
    fn neg_an_unchanged_value_is_not_sent_again() {
        let bus = EventBus::new();
        let mailbox = subscriber(&bus);
        bus.publish(Topic::Agents, json!("a"));
        assert_eq!(take(&mailbox), Some(vec![event(1, json!("a"))]));

        bus.publish(Topic::Agents, json!("a"));
        let next = taking(&mailbox);
        assert!(next.recv_timeout(WAITS).is_err(), "an unchanged value came");
        bus.publish(Topic::Agents, json!("b"));
        assert_eq!(
            next.recv_timeout(BOUND).unwrap(),
            Some(vec![event(2, json!("b"))])
        );
    }

    #[test]
    fn neg_a_value_that_went_back_to_the_one_taken_leaves_nothing_waiting() {
        let bus = EventBus::new();
        let mailbox = subscriber(&bus);
        bus.publish(Topic::Agents, json!("a"));
        take(&mailbox);

        // `b` is out of date again before it was taken: it must not be sent.
        bus.publish(Topic::Agents, json!("b"));
        bus.publish(Topic::Agents, json!("a"));

        let next = taking(&mailbox);
        assert!(next.recv_timeout(WAITS).is_err(), "a stale value came");
        mailbox.close();
        assert_eq!(next.recv_timeout(BOUND).unwrap(), None);
    }

    #[test]
    fn neg_a_mailbox_without_the_topic_gets_nothing() {
        let bus = EventBus::new();
        let mailbox = bus.mailbox();
        bus.publish(Topic::Agents, json!(1));
        assert!(!mailbox.is_wanted());
        assert!(!bus.wanted(Topic::Agents));

        let next = taking(&mailbox);
        assert!(next.recv_timeout(WAITS).is_err(), "something came");
        mailbox.close();
        assert_eq!(next.recv_timeout(BOUND).unwrap(), None);
    }

    #[test]
    fn pos_wait_wanted_wakes_on_a_subscription() {
        let bus = EventBus::new();
        let mailbox = bus.mailbox();
        let waiter = Arc::clone(&bus);
        let (done, woke) = mpsc::channel();
        thread::spawn(move || {
            let _ = done.send(waiter.wait_wanted(Topic::Agents, Duration::from_secs(60)));
        });
        assert!(woke.recv_timeout(WAITS).is_err(), "it did not wait");

        mailbox.subscribe(&[Topic::Agents]);

        assert_eq!(woke.recv_timeout(BOUND), Ok(true));
        // Already wanted: no wait.
        assert!(bus.wait_wanted(Topic::Agents, Duration::from_secs(60)));
    }

    #[test]
    fn neg_a_dropped_or_unsubscribed_mailbox_is_not_wanted() {
        let bus = EventBus::new();
        let first = subscriber(&bus);
        let second = subscriber(&bus);
        assert!(bus.wanted(Topic::Agents));

        first.unsubscribe();
        assert!(!first.is_wanted());
        assert!(bus.wanted(Topic::Agents));

        drop(second);
        assert!(!bus.wanted(Topic::Agents));
        assert!(!bus.wait_wanted(Topic::Agents, Duration::from_millis(10)));

        let third = subscriber(&bus);
        third.close();
        assert!(!third.is_wanted());
        assert!(!bus.wanted(Topic::Agents));
    }

    #[test]
    fn pos_a_new_subscription_gets_the_value_again() {
        let bus = EventBus::new();
        let mailbox = subscriber(&bus);
        bus.publish(Topic::Agents, json!("a"));
        take(&mailbox);
        // The same list again keeps what the client has.
        mailbox.subscribe(&[Topic::Agents]);
        bus.publish(Topic::Agents, json!("a"));
        mailbox.unsubscribe();
        mailbox.subscribe(&[Topic::Agents]);
        bus.publish(Topic::Agents, json!("a"));
        assert_eq!(take(&mailbox), Some(vec![event(2, json!("a"))]));
    }
}
