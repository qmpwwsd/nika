//! The activity items: what the app is told when a terminal comes to an agent or goes.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use nika_kernel::proto::{
    ACTIVITY_WINDOW, ActivityItem, ActivityKind, ActivityWindow, AgentRow, Topic,
};
use serde_json::to_value;

use crate::shared::clock::Clock;
use crate::shared::events::EventBus;

/// The latest items, published on [`Topic::Activity`] as they come.
pub(crate) struct Activity {
    bus: Arc<EventBus>,
    clock: Arc<dyn Clock>,
    log: Mutex<Log>,
}

#[derive(Default)]
struct Log {
    /// The number of the last item.
    seq: u64,
    /// Oldest first, at most [`ACTIVITY_WINDOW`].
    items: VecDeque<ActivityItem>,
}

impl Activity {
    /// No item yet; the items are published on `bus` and timed by `clock`.
    pub(crate) fn new(bus: Arc<EventBus>, clock: Arc<dyn Clock>) -> Arc<Self> {
        Arc::new(Self {
            bus,
            clock,
            log: Mutex::default(),
        })
    }

    /// Notes that `kind` happened to `agent` and publishes the window, which holds the items
    /// before it too: a reader that is behind gets one value and misses none of the last
    /// [`ACTIVITY_WINDOW`].
    pub(crate) fn add(&self, kind: ActivityKind, agent: &AgentRow) {
        // A panic of another thread leaves the log whole: no step of this stops half way.
        let mut log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        log.seq += 1;
        let item = ActivityItem {
            seq: log.seq,
            at: self.clock.unix_ms(),
            kind,
            agent: agent.id.clone(),
            project: agent.project.clone(),
            name: agent.name.clone(),
        };
        log.items.push_back(item);
        if log.items.len() > ACTIVITY_WINDOW {
            log.items.pop_front();
        }
        let window = ActivityWindow {
            items: log.items.iter().cloned().collect(),
        };
        // Published under the log's lock, so no older window can follow a newer one. A window
        // is plain text and numbers, so it always becomes a value.
        if let Ok(data) = to_value(window) {
            self.bus.publish(Topic::Activity, data);
        }
    }

    /// Notes that a terminal attached to `agent`; dropping what this gives notes that it is
    /// gone, however its view ended.
    pub(crate) fn attached(self: &Arc<Self>, agent: AgentRow) -> Attached {
        self.add(ActivityKind::Attached, &agent);
        Attached {
            activity: Arc::clone(self),
            agent,
        }
    }
}

/// One attached terminal, from its item [`ActivityKind::Attached`] to its `Detached`.
pub(crate) struct Attached {
    activity: Arc<Activity>,
    agent: AgentRow,
}

impl Drop for Attached {
    fn drop(&mut self) {
        self.activity.add(ActivityKind::Detached, &self.agent);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nika_kernel::ids::{AgentId, AgentName, ModelId, ProjectKey};
    use nika_kernel::proto::{ActivityKind, ActivityWindow, AgentRow, AgentStatus, Topic};
    use serde_json::from_value;

    use super::Activity;
    use crate::shared::clock::FakeClock;
    use crate::shared::events::{EventBus, Mailbox};

    fn agent() -> AgentRow {
        AgentRow {
            id: AgentId::from_bytes([0x11; 8]),
            project: ProjectKey::parse("2222222222222222").unwrap(),
            name: AgentName::parse("demo").unwrap(),
            model: ModelId::parse("claude-haiku-5-5").unwrap(),
            status: AgentStatus::Working,
            reason: "running".to_owned(),
            since: 1,
        }
    }

    /// Activity and a mailbox that listens to it and takes nothing until asked.
    fn listened() -> (Arc<Activity>, Arc<Mailbox>) {
        let bus = EventBus::new();
        let mailbox = bus.mailbox();
        mailbox.subscribe(&[Topic::Activity]);
        (Activity::new(bus, Arc::new(FakeClock::new())), mailbox)
    }

    /// The one window that is waiting.
    fn window(mailbox: &Mailbox) -> ActivityWindow {
        let mut events = mailbox.next().unwrap();
        assert_eq!(events.len(), 1);
        from_value(events.remove(0).data).unwrap()
    }

    #[test]
    fn neg_two_quick_items_do_not_hide_each_other() {
        let (activity, mailbox) = listened();

        activity.add(ActivityKind::Attached, &agent());
        activity.add(ActivityKind::Detached, &agent());

        let items = window(&mailbox).items;
        let got: Vec<_> = items.iter().map(|item| (item.seq, item.kind)).collect();
        assert_eq!(
            got,
            [(1, ActivityKind::Attached), (2, ActivityKind::Detached)]
        );
    }

    #[test]
    fn pos_the_window_holds_the_last_fifty() {
        let (activity, mailbox) = listened();

        for _ in 0..60 {
            activity.add(ActivityKind::Attached, &agent());
        }

        let seqs: Vec<u64> = window(&mailbox).items.iter().map(|item| item.seq).collect();
        assert_eq!(seqs, (11..=60).collect::<Vec<u64>>());
    }
}
