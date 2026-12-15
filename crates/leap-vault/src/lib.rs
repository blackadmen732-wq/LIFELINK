//! # VAULT
//!
//! The packets a phone is carrying (its own outgoing messages and other
//! people's relayed ciphertext), with:
//!
//! * a hard byte quota (the user decides how much storage to donate),
//! * eviction that follows the router's [`BufferPolicy`],
//! * removal of expired and acknowledged packets,
//! * encrypted persistence: the snapshot is sealed with a device storage key
//!   (ChaCha20-Poly1305) and written atomically, so a crash or reboot does
//!   not lose queued messages and a stolen file reveals nothing.
//!
//! Relayed packets are already end-to-end encrypted; the at-rest layer also
//! hides headers (who talks to whom) from anyone reading the phone's storage.
//!
//! A SQLite-backed store is the planned production backend (see README);
//! the API here is shaped so it can be swapped in.

use std::collections::HashMap;
use std::path::Path;

use leap_aegis::at_rest::StorageKey;
use leap_core::{LeapError, MessageId, Packet, Priority, Result};
use leap_relay::BufferPolicy;
use prost::Message;

#[derive(Clone, Debug)]
pub struct Stored {
    pub packet: Packet,
    /// Copy budget this node holds (Pulse mode).
    pub copies: u32,
    pub stored_ms: u64,
    /// This node created the message (never evicted in favour of relay traffic).
    pub own: bool,
    pub size: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PutOutcome {
    Stored { evicted: Vec<MessageId> },
    Duplicate,
    Rejected,
}

pub struct Vault {
    entries: HashMap<MessageId, Stored>,
    capacity_bytes: usize,
    used_bytes: usize,
    policy: BufferPolicy,
}

impl Vault {
    pub fn new(capacity_bytes: usize, policy: BufferPolicy) -> Self {
        Vault {
            entries: HashMap::new(),
            capacity_bytes,
            used_bytes: 0,
            policy,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }
    pub fn contains(&self, id: &MessageId) -> bool {
        self.entries.contains_key(id)
    }
    pub fn get(&self, id: &MessageId) -> Option<&Stored> {
        self.entries.get(id)
    }
    pub fn get_mut(&mut self, id: &MessageId) -> Option<&mut Stored> {
        self.entries.get_mut(id)
    }

    pub fn put(&mut self, packet: Packet, copies: u32, own: bool, now_ms: u64) -> PutOutcome {
        let id = packet.message_id();
        if self.entries.contains_key(&id) {
            return PutOutcome::Duplicate;
        }
        let size = packet.encoded_len();
        if size > self.capacity_bytes {
            return PutOutcome::Rejected;
        }
        self.purge_expired(now_ms);
        let mut evicted = Vec::new();
        while self.used_bytes + size > self.capacity_bytes {
            match self.victim(own, packet.priority()) {
                Some(v) => {
                    self.remove(&v);
                    evicted.push(v);
                }
                None => return PutOutcome::Rejected,
            }
        }
        self.used_bytes += size;
        self.entries.insert(
            id,
            Stored {
                packet,
                copies,
                stored_ms: now_ms,
                own,
                size,
            },
        );
        PutOutcome::Stored { evicted }
    }

    /// Pick what to drop to make room for an incoming packet.
    fn victim(&self, incoming_own: bool, incoming_priority: Priority) -> Option<MessageId> {
        let candidates = self.entries.iter().filter(|(_, s)| !s.own || incoming_own);
        match self.policy {
            BufferPolicy::DropOldest => candidates
                .min_by_key(|(_, s)| s.stored_ms)
                .map(|(id, _)| *id),
            BufferPolicy::LeapUtility => candidates
                // Never drop more urgent traffic to make room for less urgent traffic.
                .filter(|(_, s)| s.packet.priority() >= incoming_priority || incoming_own)
                .max_by(|(_, a), (_, b)| {
                    (
                        a.packet.priority(),
                        a.copies.min(1_000),
                        u64::MAX - a.stored_ms,
                    )
                        .cmp(&(
                            b.packet.priority(),
                            b.copies.min(1_000),
                            u64::MAX - b.stored_ms,
                        ))
                })
                .map(|(id, _)| *id),
        }
    }

    pub fn remove(&mut self, id: &MessageId) -> Option<Stored> {
        let s = self.entries.remove(id)?;
        self.used_bytes -= s.size;
        Some(s)
    }

    pub fn purge_expired(&mut self, now_ms: u64) -> Vec<MessageId> {
        let gone: Vec<MessageId> = self
            .entries
            .iter()
            .filter(|(_, s)| s.packet.is_expired(now_ms))
            .map(|(id, _)| *id)
            .collect();
        for id in &gone {
            self.remove(id);
        }
        gone
    }

    /// Ids in the order they should be offered to a neighbour.
    pub fn forwarding_order(&self, by_priority: bool) -> Vec<MessageId> {
        let mut v: Vec<(&MessageId, &Stored)> = self.entries.iter().collect();
        if by_priority {
            v.sort_by_key(|(_, s)| (s.packet.priority(), s.stored_ms));
        } else {
            v.sort_by_key(|(_, s)| s.stored_ms);
        }
        v.into_iter().map(|(id, _)| *id).collect()
    }

    pub fn ids(&self) -> Vec<MessageId> {
        self.entries.keys().copied().collect()
    }

    /// Encrypt and write a snapshot. Writes to a temp file and renames, so a
    /// crash mid-write never leaves a torn file.
    pub fn save(&self, path: &Path, key: &StorageKey) -> Result<()> {
        let snap = Snapshot {
            records: self
                .entries
                .values()
                .map(|s| Record {
                    packet: s.packet.to_bytes(),
                    copies: s.copies,
                    stored_ms: s.stored_ms,
                    own: s.own,
                })
                .collect(),
        };
        let blob = key.seal(b"LEAP-VAULT-v1", &snap.encode_to_vec())?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, blob).map_err(|e| LeapError::Io(e.to_string()))?;
        std::fs::rename(&tmp, path).map_err(|e| LeapError::Io(e.to_string()))?;
        Ok(())
    }

    pub fn load(
        path: &Path,
        key: &StorageKey,
        capacity_bytes: usize,
        policy: BufferPolicy,
        now_ms: u64,
    ) -> Result<Self> {
        let blob = std::fs::read(path).map_err(|e| LeapError::Io(e.to_string()))?;
        let snap = Snapshot::decode(key.open(b"LEAP-VAULT-v1", &blob)?.as_slice())?;
        let mut v = Vault::new(capacity_bytes, policy);
        for r in snap.records {
            let p = Packet::from_bytes(&r.packet)?;
            if !p.is_expired(now_ms) {
                v.put(p, r.copies, r.own, r.stored_ms);
            }
        }
        Ok(v)
    }
}

#[derive(Clone, PartialEq, Message)]
struct Record {
    #[prost(bytes = "vec", tag = "1")]
    packet: Vec<u8>,
    #[prost(uint32, tag = "2")]
    copies: u32,
    #[prost(uint64, tag = "3")]
    stored_ms: u64,
    #[prost(bool, tag = "4")]
    own: bool,
}

#[derive(Clone, PartialEq, Message)]
struct Snapshot {
    #[prost(message, repeated, tag = "1")]
    records: Vec<Record>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use leap_core::packet::PacketSpec;
    use leap_core::{NodeId, PacketKind};

    fn pkt(priority: Priority, size: usize, now: u64) -> Packet {
        let mut p = Packet::new(PacketSpec {
            kind: PacketKind::Data,
            id: MessageId::random(),
            src: NodeId::from_index(1),
            dst: NodeId::from_index(2),
            created_ms: now,
            lifetime_ms: 60_000,
            priority,
            copies: 4,
            ack_hash: vec![0; 32],
        });
        p.payload = vec![7; size];
        p
    }

    #[test]
    fn quota_and_leap_eviction() {
        let mut v = Vault::new(5_000, BufferPolicy::LeapUtility);
        let bulk = pkt(Priority::Bulk, 2_000, 0);
        let bulk_id = bulk.message_id();
        v.put(bulk, 4, false, 0);
        v.put(pkt(Priority::High, 2_000, 0), 4, false, 1);
        // Room for one more 2 KB packet only after evicting: the bulk one must go first.
        match v.put(pkt(Priority::High, 2_000, 0), 4, false, 2) {
            PutOutcome::Stored { evicted } => assert_eq!(evicted, vec![bulk_id]),
            o => panic!("{o:?}"),
        }
        assert!(v.used_bytes() <= 5_000);
    }

    #[test]
    fn bulk_cannot_push_out_text() {
        let mut v = Vault::new(3_000, BufferPolicy::LeapUtility);
        v.put(pkt(Priority::High, 2_000, 0), 4, false, 0);
        assert_eq!(
            v.put(pkt(Priority::Bulk, 2_000, 0), 4, false, 1),
            PutOutcome::Rejected
        );
    }

    #[test]
    fn own_messages_are_protected_from_relay_traffic() {
        let mut v = Vault::new(3_000, BufferPolicy::DropOldest);
        v.put(pkt(Priority::High, 2_000, 0), 1, true, 0);
        assert_eq!(
            v.put(pkt(Priority::High, 2_000, 0), 4, false, 1),
            PutOutcome::Rejected
        );
    }

    #[test]
    fn duplicates_and_expiry() {
        let mut v = Vault::new(100_000, BufferPolicy::DropOldest);
        let p = pkt(Priority::High, 10, 0);
        assert!(matches!(
            v.put(p.clone(), 1, false, 0),
            PutOutcome::Stored { .. }
        ));
        assert_eq!(v.put(p, 1, false, 0), PutOutcome::Duplicate);
        assert_eq!(v.purge_expired(60_000).len(), 1);
        assert!(v.is_empty());
    }

    #[test]
    fn encrypted_persistence() {
        let dir = std::env::temp_dir().join(format!("leap-vault-{}", MessageId::random().to_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vault.bin");
        let key = StorageKey::generate();
        let mut v = Vault::new(100_000, BufferPolicy::LeapUtility);
        let p = pkt(Priority::High, 100, 0);
        let id = p.message_id();
        v.put(p, 3, true, 0);
        v.save(&path, &key).unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(
            !raw.windows(16).any(|w| w == id.0),
            "message ids are not visible on disk"
        );
        let back = Vault::load(&path, &key, 100_000, BufferPolicy::LeapUtility, 10).unwrap();
        assert_eq!(back.get(&id).unwrap().copies, 3);
        assert!(Vault::load(
            &path,
            &StorageKey::generate(),
            100_000,
            BufferPolicy::LeapUtility,
            10
        )
        .is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
