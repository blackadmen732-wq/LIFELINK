//! The LEAP on-air packet.
//!
//! Encoded as Protocol Buffers with `prost` derive macros, so no `protoc`
//! toolchain is needed and any platform with a protobuf library can parse it.
//!
//! Header fields split into two groups:
//!
//! * **Immutable** (`version, kind, id, src, dst, created_ms, expires_ms,
//!   priority, ack_hash`): fixed by the sender and bound into the AEAD
//!   associated data by AEGIS, so a relay that changes any of them makes the
//!   packet fail authentication at the recipient.
//! * **Mutable per hop** (`hops_left, hop_count, copies`): relays update these
//!   while forwarding. They carry no secrets and only influence routing.

use prost::Message;

use crate::{LeapError, MessageId, NodeId, Result};

pub const PROTOCOL_VERSION: u32 = 1;
/// Hard cap on hops; protects against routing loops.
pub const MAX_HOPS: u32 = 32;
/// Messages may live at most 7 days in the network.
pub const MAX_LIFETIME_MS: u64 = 7 * 24 * 3600 * 1000;
/// Largest payload in a single packet. Media is chunked well below this.
pub const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
/// Upper bound checked *before* protobuf decoding to stop memory-exhaustion input.
pub const MAX_PACKET_BYTES: usize = MAX_PAYLOAD_BYTES + 1024;

/// What a packet carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, prost::Enumeration)]
#[repr(i32)]
pub enum PacketKind {
    /// End-to-end encrypted user data (text, media chunk, location...).
    Data = 0,
    /// A delivery acknowledgment that reveals the ack secret (see leap-echo).
    Ack = 1,
}

/// Scheduling class. Lower value = more urgent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, prost::Enumeration)]
#[repr(i32)]
pub enum Priority {
    /// Critical: acks, delivery receipts and protocol control. Always first.
    Control = 0,
    /// High: chat text, reactions and active location updates.
    High = 1,
    /// Normal: voice notes and photo previews.
    Normal = 2,
    /// Background: full photos and documents.
    Background = 3,
    /// Bulk: large videos. Always gets some bandwidth, never starved.
    Bulk = 4,
}

impl Priority {
    pub const ALL: [Priority; 5] = [
        Priority::Control,
        Priority::High,
        Priority::Normal,
        Priority::Background,
        Priority::Bulk,
    ];
    pub fn index(self) -> usize {
        self as i32 as usize
    }
}

/// The four LEAP transmission modes (plus `Hold`, a decision not to transmit now).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The neighbour *is* the recipient: send straight to it.
    Direct,
    /// The neighbour is currently connected to the recipient: forward now along the live path.
    Express,
    /// Spray a bounded number of copies across different forwarding opportunities.
    Pulse,
    /// Keep the encrypted packet and carry it until a better opportunity appears.
    Carry,
}

/// Payload of an [`PacketKind::Ack`] packet.
#[derive(Clone, PartialEq, Message)]
pub struct AckBody {
    #[prost(bytes = "vec", tag = "1")]
    pub message_id: Vec<u8>,
    /// Preimage of the data packet's `ack_hash`. Only the real recipient can know it,
    /// because the sender put it *inside* the encrypted payload.
    #[prost(bytes = "vec", tag = "2")]
    pub secret: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Packet {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(enumeration = "PacketKind", tag = "2")]
    pub kind: i32,
    #[prost(bytes = "vec", tag = "3")]
    pub id: Vec<u8>,
    #[prost(bytes = "vec", tag = "4")]
    pub src: Vec<u8>,
    #[prost(bytes = "vec", tag = "5")]
    pub dst: Vec<u8>,
    #[prost(uint64, tag = "6")]
    pub created_ms: u64,
    #[prost(uint64, tag = "7")]
    pub expires_ms: u64,
    #[prost(uint32, tag = "8")]
    pub hops_left: u32,
    #[prost(uint32, tag = "9")]
    pub hop_count: u32,
    #[prost(enumeration = "Priority", tag = "10")]
    pub priority: i32,
    /// Remaining copy budget this holder may hand out (Pulse mode).
    #[prost(uint32, tag = "11")]
    pub copies: u32,
    /// BLAKE3 commitment to the ack secret (32 bytes) for Data packets; empty for Acks.
    #[prost(bytes = "vec", tag = "12")]
    pub ack_hash: Vec<u8>,
    #[prost(bytes = "vec", tag = "13")]
    pub payload: Vec<u8>,
}

/// Arguments for building a new packet.
pub struct PacketSpec {
    pub kind: PacketKind,
    pub id: MessageId,
    pub src: NodeId,
    pub dst: NodeId,
    pub created_ms: u64,
    pub lifetime_ms: u64,
    pub priority: Priority,
    pub copies: u32,
    pub ack_hash: Vec<u8>,
}

impl Packet {
    /// Build a packet header. The payload is attached separately because AEGIS
    /// needs the header (as associated data) before it can encrypt.
    pub fn new(spec: PacketSpec) -> Self {
        Packet {
            version: PROTOCOL_VERSION,
            kind: spec.kind as i32,
            id: spec.id.0.to_vec(),
            src: spec.src.0.to_vec(),
            dst: spec.dst.0.to_vec(),
            created_ms: spec.created_ms,
            expires_ms: spec.created_ms + spec.lifetime_ms.min(MAX_LIFETIME_MS),
            hops_left: MAX_HOPS,
            hop_count: 0,
            priority: spec.priority as i32,
            copies: spec.copies.max(1),
            ack_hash: spec.ack_hash,
            payload: Vec::new(),
        }
    }

    // `kind()` and `priority()` getters are generated by prost. Invalid values
    // fall back to the enum default, which is why `validate` rejects them first.
    pub fn message_id(&self) -> MessageId {
        MessageId::from_slice(&self.id).unwrap_or_default()
    }
    pub fn src_id(&self) -> NodeId {
        NodeId::from_slice(&self.src).unwrap_or_default()
    }
    pub fn dst_id(&self) -> NodeId {
        NodeId::from_slice(&self.dst).unwrap_or_default()
    }

    pub fn is_expired(&self, now_ms: u64) -> bool {
        now_ms >= self.expires_ms
    }

    /// Structural validation every node runs before storing or forwarding.
    pub fn validate(&self, now_ms: u64) -> Result<()> {
        if self.version != PROTOCOL_VERSION {
            return Err(LeapError::Version(self.version));
        }
        if PacketKind::try_from(self.kind).is_err() {
            return Err(LeapError::Malformed("kind"));
        }
        if Priority::try_from(self.priority).is_err() {
            return Err(LeapError::Malformed("priority"));
        }
        if self.id.len() != 16 || self.src.len() != 16 || self.dst.len() != 16 {
            return Err(LeapError::Malformed("id length"));
        }
        if self.expires_ms <= self.created_ms || self.expires_ms - self.created_ms > MAX_LIFETIME_MS
        {
            return Err(LeapError::Malformed("lifetime"));
        }
        // Allow 5 minutes of clock skew between phones.
        if self.created_ms > now_ms + 5 * 60 * 1000 {
            return Err(LeapError::Malformed("created in the future"));
        }
        if self.is_expired(now_ms) {
            return Err(LeapError::Expired);
        }
        if self.hops_left > MAX_HOPS || self.hop_count > MAX_HOPS {
            return Err(LeapError::HopLimit);
        }
        if self.payload.len() > MAX_PAYLOAD_BYTES {
            return Err(LeapError::TooLarge(self.payload.len()));
        }
        match self.kind() {
            PacketKind::Data if self.ack_hash.len() != 32 => Err(LeapError::Malformed("ack hash")),
            _ => Ok(()),
        }
    }

    /// The copy a relay forwards: one hop used. `None` once the hop limit is reached.
    pub fn forwarded(&self, copies: u32) -> Option<Packet> {
        if self.hops_left == 0 {
            return None;
        }
        let mut p = self.clone();
        p.hops_left -= 1;
        p.hop_count += 1;
        p.copies = copies.max(1);
        Some(p)
    }

    /// Associated data for AEAD: every immutable header field, length-prefixed.
    pub fn aad(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(128);
        v.extend_from_slice(b"LEAP-AAD-v1");
        v.extend_from_slice(&self.version.to_be_bytes());
        v.extend_from_slice(&self.kind.to_be_bytes());
        for field in [&self.id, &self.src, &self.dst, &self.ack_hash] {
            v.extend_from_slice(&(field.len() as u32).to_be_bytes());
            v.extend_from_slice(field);
        }
        v.extend_from_slice(&self.created_ms.to_be_bytes());
        v.extend_from_slice(&self.expires_ms.to_be_bytes());
        v.extend_from_slice(&self.priority.to_be_bytes());
        v
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.encode_to_vec()
    }

    /// Decode with a size check first, so a hostile 2 GB frame is rejected
    /// before any allocation.
    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        if b.len() > MAX_PACKET_BYTES {
            return Err(LeapError::TooLarge(b.len()));
        }
        Ok(Packet::decode(b)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(now: u64) -> Packet {
        let mut p = Packet::new(PacketSpec {
            kind: PacketKind::Data,
            id: MessageId::random(),
            src: NodeId::from_index(1),
            dst: NodeId::from_index(2),
            created_ms: now,
            lifetime_ms: 60_000,
            priority: Priority::High,
            copies: 8,
            ack_hash: vec![9; 32],
        });
        p.payload = b"ciphertext".to_vec();
        p
    }

    #[test]
    fn roundtrip_and_validate() {
        let p = sample(1_000);
        let bytes = p.to_bytes();
        let q = Packet::from_bytes(&bytes).unwrap();
        assert_eq!(p, q);
        q.validate(1_500).unwrap();
        // The header is small: about 90 bytes of overhead plus the payload.
        assert!(
            bytes.len() < 110 + p.payload.len(),
            "header is {} bytes",
            bytes.len() - p.payload.len()
        );
    }

    #[test]
    fn expiry_and_hops() {
        let p = sample(1_000);
        assert_eq!(p.validate(61_000), Err(LeapError::Expired));
        let mut q = p.clone();
        q.hops_left = 0;
        assert!(q.forwarded(1).is_none());
        let f = p.forwarded(3).unwrap();
        assert_eq!((f.hops_left, f.hop_count, f.copies), (MAX_HOPS - 1, 1, 3));
    }

    #[test]
    fn aad_ignores_mutable_fields_only() {
        let p = sample(1_000);
        let f = p.forwarded(2).unwrap();
        assert_eq!(p.aad(), f.aad(), "per-hop fields must not change the AAD");
        let mut tampered = p.clone();
        tampered.dst = NodeId::from_index(3).0.to_vec();
        assert_ne!(p.aad(), tampered.aad());
        let mut prio = p.clone();
        prio.priority = Priority::Control as i32;
        assert_ne!(p.aad(), prio.aad());
    }

    #[test]
    fn rejects_garbage_and_oversize() {
        assert!(
            Packet::from_bytes(&[0xff; 64]).is_err()
                || Packet::from_bytes(&[0xff; 64])
                    .unwrap()
                    .validate(0)
                    .is_err()
        );
        assert!(matches!(
            Packet::from_bytes(&vec![0u8; MAX_PACKET_BYTES + 1]),
            Err(LeapError::TooLarge(_))
        ));
        let mut p = sample(0);
        p.ack_hash.clear();
        assert!(p.validate(1).is_err());
        let mut p = sample(0);
        p.created_ms = 10 * 60 * 1000;
        p.expires_ms = p.created_ms + 1000;
        assert!(p.validate(0).is_err(), "future timestamps are rejected");
    }
}
