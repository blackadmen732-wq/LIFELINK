//! # ECHO
//!
//! Delivery acknowledgments that relays can verify but nobody can forge.
//!
//! The sender picks a random 16-byte **ack secret**, puts it *inside* the
//! encrypted payload, and puts `BLAKE3(secret)` in the packet header (bound
//! by AEGIS so it cannot be swapped). Only the real recipient can decrypt the
//! secret, so revealing it proves delivery.
//!
//! Any relay holding a copy can check `BLAKE3(revealed) == ack_hash` without
//! knowing anyone's keys, then delete its now-useless copy and pass the ack on
//! (an *anti-packet*). That frees storage and airtime across the network,
//! which is the main reason LEAP spends fewer bytes than flooding.

use std::collections::HashMap;

use leap_core::MessageId;
use rand::RngCore;

pub type AckSecret = [u8; 16];
pub type AckHash = [u8; 32];

pub fn ack_hash(secret: &AckSecret) -> AckHash {
    let mut h = blake3::Hasher::new_derive_key("LEAP-ECHO-v1 ack commitment");
    h.update(secret);
    *h.finalize().as_bytes()
}

/// New secret and its public commitment.
pub fn new_ack() -> (AckSecret, AckHash) {
    let mut s = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut s);
    (s, ack_hash(&s))
}

pub fn verify(secret: &[u8], hash: &[u8]) -> bool {
    match (<&[u8; 16]>::try_from(secret), <&[u8; 32]>::try_from(hash)) {
        (Ok(s), Ok(h)) => constant_time_eq(&ack_hash(s), h),
        _ => false,
    }
}

fn constant_time_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

/// Acks this node has verified, kept until the original message would have expired.
#[derive(Default)]
pub struct AckTable {
    acks: HashMap<MessageId, (AckSecret, u64)>,
}

impl AckTable {
    pub fn insert(&mut self, id: MessageId, secret: AckSecret, expires_ms: u64) -> bool {
        self.acks.insert(id, (secret, expires_ms)).is_none()
    }
    pub fn contains(&self, id: &MessageId) -> bool {
        self.acks.contains_key(id)
    }
    pub fn get(&self, id: &MessageId) -> Option<&(AckSecret, u64)> {
        self.acks.get(id)
    }
    pub fn purge(&mut self, now_ms: u64) {
        self.acks.retain(|_, (_, exp)| *exp > now_ms);
    }
    pub fn iter(&self) -> impl Iterator<Item = (&MessageId, &(AckSecret, u64))> {
        self.acks.iter()
    }
    pub fn len(&self) -> usize {
        self.acks.len()
    }
    pub fn is_empty(&self) -> bool {
        self.acks.is_empty()
    }
}

/// Status shown next to a sent message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryStatus {
    /// Safely stored on this phone; waiting for a route.
    Queued,
    /// At least one copy left this phone.
    Sent { copies_out: u32 },
    /// The recipient proved receipt.
    Delivered { at_ms: u64 },
    /// Expired before any proof of delivery arrived.
    Expired,
}

struct Outgoing {
    hash: AckHash,
    expires_ms: u64,
    status: DeliveryStatus,
}

/// Sender-side tracking of everything this phone sent.
#[derive(Default)]
pub struct Outbox {
    items: HashMap<MessageId, Outgoing>,
}

impl Outbox {
    pub fn track(&mut self, id: MessageId, hash: AckHash, expires_ms: u64) {
        self.items.insert(
            id,
            Outgoing {
                hash,
                expires_ms,
                status: DeliveryStatus::Queued,
            },
        );
    }
    pub fn mark_sent(&mut self, id: &MessageId) {
        if let Some(o) = self.items.get_mut(id) {
            o.status = match o.status {
                DeliveryStatus::Queued => DeliveryStatus::Sent { copies_out: 1 },
                DeliveryStatus::Sent { copies_out } => DeliveryStatus::Sent {
                    copies_out: copies_out + 1,
                },
                s => s,
            };
        }
    }
    /// Returns true when this ack newly proves delivery of one of our messages.
    pub fn on_ack(&mut self, id: &MessageId, secret: &[u8], now_ms: u64) -> bool {
        match self.items.get_mut(id) {
            Some(o)
                if !matches!(o.status, DeliveryStatus::Delivered { .. })
                    && verify(secret, &o.hash) =>
            {
                o.status = DeliveryStatus::Delivered { at_ms: now_ms };
                true
            }
            _ => false,
        }
    }
    pub fn status(&self, id: &MessageId) -> Option<DeliveryStatus> {
        self.items.get(id).map(|o| o.status)
    }
    /// Mark undelivered messages past expiry; returns their ids.
    pub fn expire(&mut self, now_ms: u64) -> Vec<MessageId> {
        let mut out = Vec::new();
        for (id, o) in self.items.iter_mut() {
            if o.expires_ms <= now_ms
                && !matches!(
                    o.status,
                    DeliveryStatus::Delivered { .. } | DeliveryStatus::Expired
                )
            {
                o.status = DeliveryStatus::Expired;
                out.push(*id);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ack_verification() {
        let (s, h) = new_ack();
        assert!(verify(&s, &h));
        let mut wrong = s;
        wrong[0] ^= 1;
        assert!(!verify(&wrong, &h));
        assert!(!verify(&s[..15], &h));
    }

    #[test]
    fn outbox_lifecycle() {
        let mut o = Outbox::default();
        let id = MessageId::random();
        let (s, h) = new_ack();
        o.track(id, h, 1_000);
        assert_eq!(o.status(&id), Some(DeliveryStatus::Queued));
        o.mark_sent(&id);
        o.mark_sent(&id);
        assert_eq!(o.status(&id), Some(DeliveryStatus::Sent { copies_out: 2 }));
        assert!(!o.on_ack(&id, &[0; 16], 10), "forged ack ignored");
        assert!(o.on_ack(&id, &s, 10));
        assert!(!o.on_ack(&id, &s, 11), "second ack is not news");
        assert_eq!(o.status(&id), Some(DeliveryStatus::Delivered { at_ms: 10 }));
        assert!(
            o.expire(2_000).is_empty(),
            "delivered messages never expire"
        );
    }
}
