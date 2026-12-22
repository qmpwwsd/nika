//! A small map that keeps the entries used most recently.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::num::NonZeroUsize;

/// At most `max` entries: a new one past that drops the one used longest ago.
#[derive(Debug)]
pub struct Lru<K, V> {
    max: NonZeroUsize,
    /// Each value with the turn it was last used at.
    entries: HashMap<K, (u64, V)>,
    /// The keys by that turn, the oldest first.
    used: BTreeMap<u64, K>,
    turn: u64,
}

impl<K: Eq + Hash + Clone, V> Lru<K, V> {
    /// An empty map that holds at most `max` entries.
    #[must_use]
    pub fn new(max: NonZeroUsize) -> Self {
        Self {
            max,
            entries: HashMap::new(),
            used: BTreeMap::new(),
            turn: 0,
        }
    }

    /// The value of `key`, which counts as a use.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let (used_at, value) = self.entries.get_mut(key)?;
        self.turn += 1;
        if let Some(kept) = self.used.remove(used_at) {
            self.used.insert(self.turn, kept);
        }
        *used_at = self.turn;
        Some(value)
    }

    /// Whether `key` is held. It does not count as a use.
    #[must_use]
    pub fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    /// Sets the value of `key`, which counts as a use.
    pub fn insert(&mut self, key: K, value: V) {
        self.turn += 1;
        if let Some((used_at, _)) = self.entries.insert(key.clone(), (self.turn, value)) {
            self.used.remove(&used_at);
        }
        self.used.insert(self.turn, key);
        self.trim();
    }

    /// Changes the maximum; entries past it leave at once.
    pub fn resize(&mut self, max: NonZeroUsize) {
        self.max = max;
        self.trim();
    }

    /// How many entries are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Drops the oldest entries past the maximum.
    fn trim(&mut self) {
        while self.entries.len() > self.max.get() {
            let Some((_, oldest)) = self.used.pop_first() else {
                return;
            };
            self.entries.remove(&oldest);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use super::Lru;

    fn cache(max: usize) -> Lru<&'static str, u32> {
        Lru::new(NonZeroUsize::new(max).unwrap())
    }

    /// The keys of `all` the cache holds, asked without refreshing any.
    fn held(lru: &Lru<&'static str, u32>, all: &[&'static str]) -> Vec<&'static str> {
        all.iter()
            .copied()
            .filter(|key| lru.contains(key))
            .collect()
    }

    #[test]
    fn pos_the_oldest_leaves_past_the_maximum_and_get_refreshes() {
        let mut lru = cache(2);
        assert!(lru.is_empty());
        lru.insert("a", 1);
        lru.insert("b", 2);
        assert_eq!(lru.get(&"a"), Some(&1));
        lru.insert("c", 3);
        assert_eq!(held(&lru, &["a", "b", "c"]), ["a", "c"]);
        assert_eq!(lru.len(), 2);
        assert!(!lru.is_empty());
    }

    #[test]
    fn pos_an_existing_key_is_replaced_and_refreshed() {
        let mut lru = cache(2);
        lru.insert("a", 1);
        lru.insert("b", 2);
        lru.insert("a", 9);
        assert_eq!(lru.len(), 2);
        lru.insert("c", 3);
        assert_eq!(held(&lru, &["a", "b", "c"]), ["a", "c"]);
        assert_eq!(lru.get(&"a"), Some(&9));
    }

    #[test]
    fn pos_resize_shrinks_at_once_and_grows_without_loss() {
        let mut lru = cache(4);
        for (key, value) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
            lru.insert(key, value);
        }
        lru.resize(NonZeroUsize::new(2).unwrap());
        assert_eq!(held(&lru, &["a", "b", "c", "d"]), ["c", "d"]);
        lru.resize(NonZeroUsize::new(5).unwrap());
        assert_eq!(held(&lru, &["a", "b", "c", "d"]), ["c", "d"]);
        for (key, value) in [("e", 5), ("f", 6), ("g", 7)] {
            lru.insert(key, value);
        }
        assert_eq!(lru.len(), 5);
        assert_eq!(lru.get(&"c"), Some(&3));
    }

    #[test]
    fn neg_contains_and_a_miss_do_not_refresh() {
        let mut lru = cache(2);
        lru.insert("a", 1);
        lru.insert("b", 2);
        assert!(lru.contains(&"a"));
        assert_eq!(lru.get(&"x"), None);
        lru.insert("c", 3);
        assert_eq!(held(&lru, &["a", "b", "c"]), ["b", "c"]);
    }
}
