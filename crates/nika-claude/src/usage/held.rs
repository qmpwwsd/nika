//! The messages of a scan that may still get another line, so that each counts once.

use super::UsageEntry;

/// The most messages held at once. The one not seen for the longest is over when one more comes.
const HELD_MAX: usize = 32;

/// One message with an id.
struct Slot {
    id: String,
    /// The numbers of its last line.
    entry: UsageEntry,
    /// An earlier scan counted these numbers.
    counted: bool,
}

impl Slot {
    fn give(&self, each: &mut dyn FnMut(&UsageEntry)) {
        if !self.counted {
            each(&self.entry);
        }
    }
}

/// The state of one scan. It has no `Debug`, so that no id is shown.
pub(super) struct Held {
    /// The one seen last is at the end.
    slots: Vec<Slot>,
    /// The assistant entry right before the next one.
    last: Option<UsageEntry>,
    /// An assistant entry was taken, so `last` is one of this scan.
    taken: bool,
}

impl Held {
    /// The state of a scan that starts after `last`.
    pub(super) fn after(last: Option<UsageEntry>) -> Self {
        Self {
            slots: Vec::new(),
            last,
            taken: false,
        }
    }

    /// Takes the next entry. Without an id it counts at once, unless it repeats the one right
    /// before it. With an id it is held: a later line of its message replaces its numbers.
    pub(super) fn take(
        &mut self,
        id: Option<String>,
        entry: UsageEntry,
        each: &mut dyn FnMut(&UsageEntry),
    ) {
        let repeat = self.last.as_ref().is_some_and(|last| last.repeats(&entry));
        // The entry before the first one is from an earlier scan, which kept no id.
        let counted_before = repeat && !self.taken;
        self.last = Some(entry.clone());
        self.taken = true;
        match id {
            Some(id) => self.hold(id, entry, counted_before, each),
            None if !repeat => each(&entry),
            None => {}
        }
    }

    fn hold(
        &mut self,
        id: String,
        entry: UsageEntry,
        counted: bool,
        each: &mut dyn FnMut(&UsageEntry),
    ) {
        let slot = match self.slots.iter().position(|slot| slot.id == id) {
            Some(at) => {
                let mut slot = self.slots.remove(at);
                slot.counted &= slot.entry.repeats(&entry);
                slot.entry = entry;
                slot
            }
            None => Slot { id, entry, counted },
        };
        self.slots.push(slot);
        if self.slots.len() > HELD_MAX {
            self.slots.remove(0).give(each);
        }
    }

    /// Gives `each` the messages still held, and the last assistant entry.
    pub(super) fn finish(self, each: &mut dyn FnMut(&UsageEntry)) -> Option<UsageEntry> {
        for slot in &self.slots {
            slot.give(each);
        }
        self.last
    }
}
