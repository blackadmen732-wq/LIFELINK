//! Bounded duplicate suppression.
//!
//! Every node remembers which message ids it has already handled until those
//! messages expire. This is what makes "zero duplicate messages shown to the
//! recipient" a hard guarantee rather than a hope, and it stops relays from
//! re-forwarding packets they already carried.

use std::collections::{HashMap, VecDeque};

use crate::MessageId;

pub struct SeenCache {
    capacity: usize,
    entries: HashMap<MessageId, u64>,
    order: VecDeque<MessageId>,
}

impl SeenCache {
    pub fn new(capacity: usize) -> Self {
        SeenCache {
            capacity: capacity.max(1),
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    /// Record `id` until `expires_ms`. Returns `true` if it was new.
    pub fn insert(&mut self, id: MessageId, expires_ms: u64, now_ms: u64) -> bool {
        if let Some(exp) = self.entries.get(&id) {
            if *exp > now_ms {
                return false;
            }
        }
        if self.entries.len() >= self.capacity {
            self.purge(now_ms);
        }
        while self.entries.len() >= self.capacity {
            // Still full: forget the oldest entry. A forgotten id can only cause a
            // duplicate *relay*, never a duplicate display, because the recipient's
            // cache keeps entries for its own messages separately (see leap-node).
            match self.order.pop_front() {
                Some(old) => {
                    self.entries.remove(&old);
                }
                None => break,
            }
        }
        if self.entries.insert(id, expires_ms).is_none() {
            self.order.push_back(id);
        }
        true
    }

    pub fn contains(&self, id: &MessageId, now_ms: u64) -> bool {
        self.entries.get(id).map(|e| *e > now_ms).unwrap_or(false)
    }

    pub fn purge(&mut self, now_ms: u64) {
        self.entries.retain(|_, exp| *exp > now_ms);
        let entries = &self.entries;
        self.order.retain(|id| entries.contains_key(id));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn ids(&self) -> impl Iterator<Item = (&MessageId, &u64)> {
        self.entries.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_and_expiry() {
        let mut c = SeenCache::new(10);
        let id = MessageId::random();
        assert!(c.insert(id, 100, 0));
        assert!(!c.insert(id, 100, 50));
        assert!(c.contains(&id, 99));
        assert!(!c.contains(&id, 100));
        assert!(c.insert(id, 200, 150), "expired entries can be reused");
    }

    #[test]
    fn bounded() {
        let mut c = SeenCache::new(3);
        let ids: Vec<_> = (0..5).map(|_| MessageId::random()).collect();
        for id in &ids {
            c.insert(*id, 1_000, 0);
        }
        assert_eq!(c.len(), 3);
        assert!(!c.contains(&ids[0], 0));
        assert!(c.contains(&ids[4], 0));
    }
}
