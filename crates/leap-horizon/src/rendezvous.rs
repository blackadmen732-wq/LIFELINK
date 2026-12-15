//! Rendezvous mailboxes.
//!
//! Two contacts derive the same 16-byte mailbox address from their shared
//! secret (their X25519 agreement, computed by IDENTITY/AEGIS) and the current
//! day. A sender's packet can be left at that address on any gateway, anchor
//! or bridge server; the recipient polls the address when it has a path.
//!
//! * Nobody else can compute the address, so a server cannot tell who talks to whom.
//! * It changes every day, so it is not a permanent tracking handle.
//! * Packets stay end-to-end encrypted; the mailbox only stores bytes.

use std::collections::{HashMap, VecDeque};

pub const MAILBOX_EPOCH_MS: u64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MailboxAddress(pub [u8; 16]);

impl MailboxAddress {
    /// `shared_secret` must be the same on both sides (X25519 of the pair).
    /// Direction is included so each side has its own inbox.
    pub fn derive(shared_secret: &[u8; 32], recipient: &[u8; 16], now_ms: u64) -> Self {
        let mut h = blake3::Hasher::new_derive_key("LEAP-RENDEZVOUS-v1 mailbox");
        h.update(shared_secret);
        h.update(recipient);
        h.update(&(now_ms / MAILBOX_EPOCH_MS).to_le_bytes());
        let mut a = [0u8; 16];
        a.copy_from_slice(&h.finalize().as_bytes()[..16]);
        MailboxAddress(a)
    }
    /// Addresses the recipient should poll: today's and yesterday's.
    pub fn poll_set(shared_secret: &[u8; 32], me: &[u8; 16], now_ms: u64) -> [Self; 2] {
        [
            Self::derive(shared_secret, me, now_ms),
            Self::derive(shared_secret, me, now_ms.saturating_sub(MAILBOX_EPOCH_MS)),
        ]
    }
}

/// Bounded in-memory mailbox store, as a gateway, anchor or bridge would host.
pub struct MailboxStore {
    boxes: HashMap<MailboxAddress, VecDeque<Vec<u8>>>,
    per_box: usize,
    max_boxes: usize,
}

impl MailboxStore {
    pub fn new(per_box: usize, max_boxes: usize) -> Self {
        MailboxStore {
            boxes: HashMap::new(),
            per_box,
            max_boxes,
        }
    }
    /// Returns false when the store is full (the sender keeps its copy).
    pub fn put(&mut self, addr: MailboxAddress, packet: Vec<u8>) -> bool {
        if !self.boxes.contains_key(&addr) && self.boxes.len() >= self.max_boxes {
            return false;
        }
        let q = self.boxes.entry(addr).or_default();
        if q.len() >= self.per_box {
            q.pop_front();
        }
        q.push_back(packet);
        true
    }
    pub fn fetch(&mut self, addr: &MailboxAddress) -> Vec<Vec<u8>> {
        self.boxes
            .remove(addr)
            .map(|q| q.into_iter().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_agree_outsiders_cannot() {
        let secret = [7u8; 32];
        let bob = [2u8; 16];
        let now = 5 * MAILBOX_EPOCH_MS + 100;
        let a = MailboxAddress::derive(&secret, &bob, now);
        assert!(MailboxAddress::poll_set(&secret, &bob, now).contains(&a));
        assert_ne!(
            a,
            MailboxAddress::derive(&[8u8; 32], &bob, now),
            "other pair"
        );
        assert_ne!(
            a,
            MailboxAddress::derive(&secret, &[1u8; 16], now),
            "other direction"
        );
        assert_ne!(
            a,
            MailboxAddress::derive(&secret, &bob, now + MAILBOX_EPOCH_MS),
            "rotates daily"
        );
        // Left late yesterday, collected early today.
        let late = MailboxAddress::derive(&secret, &bob, now - 200);
        assert!(MailboxAddress::poll_set(&secret, &bob, now).contains(&late));
    }

    #[test]
    fn store_is_bounded() {
        let mut s = MailboxStore::new(2, 1);
        let a = MailboxAddress([1; 16]);
        assert!(s.put(a, vec![1]));
        assert!(s.put(a, vec![2]));
        assert!(s.put(a, vec![3]));
        assert!(!s.put(MailboxAddress([2; 16]), vec![9]));
        assert_eq!(s.fetch(&a), vec![vec![2], vec![3]]);
        assert!(s.fetch(&a).is_empty());
    }
}
