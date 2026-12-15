//! Priority scheduling with starvation protection.
//!
//! `Control` is served strictly first (acks are tiny and unlock buffer space
//! everywhere). The other four classes (High, Normal, Background, Bulk) share
//! the link by **deficit round robin** with weights 8 : 4 : 2 : 1, so chat stays
//! snappy while a video still gets at least a fixed share of airtime. Media is
//! queued chunk by chunk, so a text that arrives mid-transfer goes out after at
//! most one chunk: transfers are interruptible by construction. Each class has a bounded queue so a
//! flood of one class cannot exhaust memory.

use std::collections::VecDeque;

use leap_core::{LeapError, Priority, Result};

const CLASSES: usize = 5;
const WEIGHTS: [u64; CLASSES] = [0, 8, 4, 2, 1];
const QUANTUM_BYTES: u64 = 4 * 1024;

pub struct PriorityScheduler<T> {
    queues: [VecDeque<(usize, T)>; CLASSES],
    deficit: [u64; CLASSES],
    capacity_per_class: usize,
    cursor: usize,
    visited: bool,
}

impl<T> PriorityScheduler<T> {
    pub fn new(capacity_per_class: usize) -> Self {
        PriorityScheduler {
            queues: std::array::from_fn(|_| VecDeque::new()),
            deficit: [0; CLASSES],
            capacity_per_class,
            cursor: 1,
            visited: false,
        }
    }

    /// Queue an item of `size` bytes. Fails (back-pressure) when the class is full.
    pub fn push(&mut self, priority: Priority, size: usize, item: T) -> Result<()> {
        let q = &mut self.queues[priority.index()];
        if q.len() >= self.capacity_per_class {
            return Err(LeapError::StorageFull);
        }
        q.push_back((size, item));
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.queues.iter().map(|q| q.len()).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Next item to transmit.
    pub fn pop(&mut self) -> Option<(Priority, T)> {
        if let Some((_, item)) = self.queues[0].pop_front() {
            return Some((Priority::Control, item));
        }
        if self.queues[1..].iter().all(|q| q.is_empty()) {
            return None;
        }
        loop {
            let c = self.cursor;
            if self.queues[c].is_empty() {
                self.deficit[c] = 0;
                self.advance();
                continue;
            }
            // Standard DRR: a class earns its quantum once per visit...
            if !self.visited {
                self.deficit[c] += WEIGHTS[c] * QUANTUM_BYTES;
                self.visited = true;
            }
            // ...and is served while it can afford its head-of-line item.
            let size = self.queues[c].front().map(|(s, _)| *s as u64).unwrap_or(0);
            if self.deficit[c] >= size {
                self.deficit[c] -= size;
                let (_, item) = self.queues[c].pop_front().unwrap();
                if self.queues[c].is_empty() {
                    self.deficit[c] = 0;
                }
                return Some((Priority::ALL[c], item));
            }
            self.advance();
        }
    }

    fn advance(&mut self) {
        self.cursor = if self.cursor == CLASSES - 1 {
            1
        } else {
            self.cursor + 1
        };
        self.visited = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_first() {
        let mut s = PriorityScheduler::new(100);
        s.push(Priority::Bulk, 1000, "chunk").unwrap();
        s.push(Priority::Control, 40, "ack").unwrap();
        assert_eq!(s.pop().unwrap().1, "ack");
    }

    #[test]
    fn text_overtakes_a_queued_video() {
        let mut s = PriorityScheduler::new(10_000);
        for i in 0..20 {
            s.push(Priority::Bulk, 32 * 1024, format!("chunk{i}"))
                .unwrap();
        }
        s.push(Priority::High, 1024, "hello".to_string()).unwrap();
        assert_eq!(
            s.pop().unwrap().1,
            "hello",
            "a new text jumps the 640 KB video queue"
        );
    }

    #[test]
    fn video_is_not_starved_by_a_text_flood() {
        let mut s = PriorityScheduler::new(10_000);
        for i in 0..50 {
            s.push(Priority::Bulk, 32 * 1024, i).unwrap();
        }
        for i in 0..5_000 {
            s.push(Priority::High, 1024, 1_000 + i).unwrap();
        }
        let chunks = (0..1_000)
            .filter(|_| s.pop().unwrap().0 == Priority::Bulk)
            .count();
        // Weights 8:1 with 1 KB texts and 32 KB chunks: roughly one chunk per 256 texts.
        assert!(
            (3..=5).contains(&chunks),
            "bulk got {chunks} chunks during a text flood"
        );
    }

    #[test]
    fn bounded_queues() {
        let mut s = PriorityScheduler::new(2);
        s.push(Priority::Normal, 1, 1).unwrap();
        s.push(Priority::Normal, 1, 2).unwrap();
        assert!(s.push(Priority::Normal, 1, 3).is_err());
        assert!(s.push(Priority::Bulk, 1, 4).is_ok());
    }

    #[test]
    fn every_class_gets_bandwidth_under_full_load() {
        let mut s = PriorityScheduler::new(100_000);
        for i in 0..20_000 {
            s.push(Priority::High, 1024, i).unwrap();
            s.push(Priority::Normal, 4 * 1024, i).unwrap();
            s.push(Priority::Background, 32 * 1024, i).unwrap();
            s.push(Priority::Bulk, 32 * 1024, i).unwrap();
        }
        let mut bytes = [0u64; CLASSES];
        let size = [0, 1024, 4 * 1024, 32 * 1024, 32 * 1024];
        for _ in 0..5_000 {
            let (p, _) = s.pop().unwrap();
            bytes[p.index()] += size[p.index()];
        }
        // Byte shares follow the 8:4:2:1 weights (within a chunk of slack).
        let total: u64 = bytes.iter().sum();
        let share = |c: usize| bytes[c] as f64 / total as f64;
        assert!((share(1) - 8.0 / 15.0).abs() < 0.05, "high {}", share(1));
        assert!((share(4) - 1.0 / 15.0).abs() < 0.05, "bulk {}", share(4));
        assert!(bytes[3] > 0 && bytes[4] > 0);
    }
}
