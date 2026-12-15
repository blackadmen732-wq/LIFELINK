use std::fmt;

use rand::RngCore;

use crate::{LeapError, Result};

/// A device's network identity: the first 16 bytes of
/// BLAKE3("LEAP-NodeId-v1" || ed25519 public key).
///
/// 16 bytes (128 bits) is enough to make accidental collisions negligible
/// while keeping every packet header small.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct NodeId(pub [u8; 16]);

impl NodeId {
    pub const LEN: usize = 16;

    pub fn from_public_key(signing_public_key: &[u8; 32]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"LEAP-NodeId-v1");
        h.update(signing_public_key);
        let mut out = [0u8; 16];
        out.copy_from_slice(&h.finalize().as_bytes()[..16]);
        NodeId(out)
    }

    pub fn from_slice(b: &[u8]) -> Result<Self> {
        let arr: [u8; 16] = b
            .try_into()
            .map_err(|_| LeapError::Malformed("node id length"))?;
        Ok(NodeId(arr))
    }

    /// Short human-readable code, e.g. `7A92-F831-BC62` (first 48 bits).
    /// Used in the UI only; routing always uses the full 128-bit id.
    pub fn short_code(&self) -> String {
        let h = hex::encode_upper(&self.0[..6]);
        format!("{}-{}-{}", &h[0..4], &h[4..8], &h[8..12])
    }

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    pub fn from_hex(s: &str) -> Result<Self> {
        let v = hex::decode(s).map_err(|_| LeapError::Malformed("node id hex"))?;
        Self::from_slice(&v)
    }

    /// Small integer constructor used by the simulator and tests.
    pub fn from_index(i: u32) -> Self {
        let mut b = [0u8; 16];
        b[..4].copy_from_slice(&i.to_be_bytes());
        NodeId(b)
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeId({})", self.short_code())
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.short_code())
    }
}

/// A globally unique message identifier, random 128 bits chosen by the sender.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct MessageId(pub [u8; 16]);

impl MessageId {
    pub fn random() -> Self {
        let mut b = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut b);
        MessageId(b)
    }

    pub fn from_slice(b: &[u8]) -> Result<Self> {
        let arr: [u8; 16] = b
            .try_into()
            .map_err(|_| LeapError::Malformed("message id length"))?;
        Ok(MessageId(arr))
    }

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    pub fn from_hex(s: &str) -> Result<Self> {
        let v = hex::decode(s).map_err(|_| LeapError::Malformed("message id hex"))?;
        Self::from_slice(&v)
    }
}

impl fmt::Debug for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MessageId({})", &hex::encode(self.0)[..12])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_code_format() {
        let id = NodeId::from_public_key(&[7u8; 32]);
        let code = id.short_code();
        assert_eq!(code.len(), 14);
        assert_eq!(code.matches('-').count(), 2);
        assert_eq!(NodeId::from_hex(&id.to_hex()).unwrap(), id);
    }

    #[test]
    fn node_id_depends_on_key() {
        assert_ne!(
            NodeId::from_public_key(&[1; 32]),
            NodeId::from_public_key(&[2; 32])
        );
    }

    #[test]
    fn message_ids_are_unique() {
        let a = MessageId::random();
        let b = MessageId::random();
        assert_ne!(a, b);
    }
}
