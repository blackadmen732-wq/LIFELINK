//! # IDENTITY
//!
//! A LIFELINK account is a pair of keys generated on the phone; there is no
//! phone number and no central account server.
//!
//! * **Ed25519** signing key: proves who sent something. Its hash is the [`NodeId`].
//! * **X25519** key-agreement key: lets others encrypt to this person (used by AEGIS).
//!
//! People add each other by scanning a [`ContactCard`] QR code. The card is
//! self-signed, so a tampered card (for example a swapped encryption key) is
//! rejected. [`safety_number`] gives both people the same 60-digit number to
//! compare in person, the same idea Signal uses to detect impersonation.

use std::collections::HashMap;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use leap_core::{LeapError, NodeId, Result};
use rand::rngs::OsRng;
use x25519_dalek::{PublicKey as DhPublic, StaticSecret};
use zeroize::Zeroizing;

/// Prefix of the QR payload. Upper-case hex keeps the QR code in the compact
/// "alphanumeric" encoding mode.
pub const CARD_PREFIX: &str = "LIFELINK1:";
const MAX_NAME_BYTES: usize = 64;

/// The private side of an account. Never leaves the device; the platform layer
/// should keep [`Identity::export_secret`] in the Android Keystore / iOS Keychain.
pub struct Identity {
    signing: SigningKey,
    dh: StaticSecret,
    node_id: NodeId,
    display_name: String,
}

impl Identity {
    pub fn generate(display_name: &str) -> Self {
        let signing = SigningKey::generate(&mut OsRng);
        let dh = StaticSecret::random_from_rng(OsRng);
        Self::from_parts(signing, dh, display_name)
    }

    fn from_parts(signing: SigningKey, dh: StaticSecret, display_name: &str) -> Self {
        let node_id = NodeId::from_public_key(signing.verifying_key().as_bytes());
        Identity {
            signing,
            dh,
            node_id,
            display_name: clamp_name(display_name),
        }
    }

    /// 64 secret bytes (signing seed || DH secret) for secure platform storage.
    pub fn export_secret(&self) -> Zeroizing<[u8; 64]> {
        let mut out = Zeroizing::new([0u8; 64]);
        out[..32].copy_from_slice(&self.signing.to_bytes());
        out[32..].copy_from_slice(&self.dh.to_bytes());
        out
    }

    pub fn import_secret(secret: &[u8; 64], display_name: &str) -> Self {
        let mut s = [0u8; 32];
        s.copy_from_slice(&secret[..32]);
        let signing = SigningKey::from_bytes(&s);
        let mut d = [0u8; 32];
        d.copy_from_slice(&secret[32..]);
        let dh = StaticSecret::from(d);
        Self::from_parts(signing, dh, display_name)
    }

    pub fn node_id(&self) -> NodeId {
        self.node_id
    }
    pub fn display_name(&self) -> &str {
        &self.display_name
    }
    pub fn dh_secret(&self) -> &StaticSecret {
        &self.dh
    }

    pub fn sign(&self, msg: &[u8]) -> [u8; 64] {
        self.signing.sign(msg).to_bytes()
    }

    pub fn public(&self) -> PublicIdentity {
        PublicIdentity {
            node_id: self.node_id,
            sign_pk: self.signing.verifying_key().to_bytes(),
            dh_pk: DhPublic::from(&self.dh).to_bytes(),
            display_name: self.display_name.clone(),
        }
    }

    /// The signed card shown as a QR code.
    pub fn contact_card(&self) -> ContactCard {
        let public = self.public();
        let signature = self.sign(&public.card_transcript());
        ContactCard { public, signature }
    }
}

fn clamp_name(name: &str) -> String {
    let mut n: String = name.trim().chars().filter(|c| !c.is_control()).collect();
    while n.len() > MAX_NAME_BYTES {
        n.pop();
    }
    n
}

/// Everything others need to know about an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicIdentity {
    pub node_id: NodeId,
    pub sign_pk: [u8; 32],
    pub dh_pk: [u8; 32],
    pub display_name: String,
}

impl PublicIdentity {
    fn card_transcript(&self) -> Vec<u8> {
        let mut v = b"LEAP-CARD-v1".to_vec();
        v.extend_from_slice(&self.sign_pk);
        v.extend_from_slice(&self.dh_pk);
        v.extend_from_slice(self.display_name.as_bytes());
        v
    }

    pub fn verify(&self, msg: &[u8], sig: &[u8; 64]) -> bool {
        match VerifyingKey::from_bytes(&self.sign_pk) {
            Ok(vk) => vk.verify_strict(msg, &Signature::from_bytes(sig)).is_ok(),
            Err(_) => false,
        }
    }

    pub fn dh_public(&self) -> DhPublic {
        DhPublic::from(self.dh_pk)
    }
}

/// A self-signed public identity, exchanged by QR code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactCard {
    pub public: PublicIdentity,
    pub signature: [u8; 64],
}

impl ContactCard {
    pub fn encode(&self) -> String {
        let mut raw = Vec::with_capacity(160);
        raw.extend_from_slice(&self.public.sign_pk);
        raw.extend_from_slice(&self.public.dh_pk);
        raw.extend_from_slice(&self.signature);
        raw.extend_from_slice(self.public.display_name.as_bytes());
        format!("{CARD_PREFIX}{}", hex::encode_upper(raw))
    }

    /// Parse and verify a scanned card. Fails if anything was altered.
    pub fn decode(s: &str) -> Result<Self> {
        let body = s
            .trim()
            .strip_prefix(CARD_PREFIX)
            .ok_or(LeapError::Malformed("card prefix"))?;
        let raw = hex::decode(body).map_err(|_| LeapError::Malformed("card hex"))?;
        if raw.len() < 128 || raw.len() > 128 + MAX_NAME_BYTES {
            return Err(LeapError::Malformed("card length"));
        }
        let sign_pk: [u8; 32] = raw[0..32].try_into().unwrap();
        let dh_pk: [u8; 32] = raw[32..64].try_into().unwrap();
        let signature: [u8; 64] = raw[64..128].try_into().unwrap();
        let display_name = String::from_utf8(raw[128..].to_vec())
            .map_err(|_| LeapError::Malformed("card name"))?;
        let public = PublicIdentity {
            node_id: NodeId::from_public_key(&sign_pk),
            sign_pk,
            dh_pk,
            display_name,
        };
        if !public.verify(&public.card_transcript(), &signature) {
            return Err(LeapError::Crypto("card signature"));
        }
        Ok(ContactCard { public, signature })
    }
}

/// 60 digits both people see identically; comparing them in person rules out
/// a man-in-the-middle during contact exchange.
pub fn safety_number(a: &PublicIdentity, b: &PublicIdentity) -> String {
    let (first, second) = if a.sign_pk <= b.sign_pk {
        (a, b)
    } else {
        (b, a)
    };
    let mut h = blake3::Hasher::new_derive_key("LIFELINK safety number v1");
    for p in [first, second] {
        h.update(&p.sign_pk);
        h.update(&p.dh_pk);
    }
    let mut xof = h.finalize_xof();
    let mut digits = String::new();
    let mut buf = [0u8; 5];
    for i in 0..12 {
        xof.fill(&mut buf);
        let n = u64::from_be_bytes([0, 0, 0, buf[0], buf[1], buf[2], buf[3], buf[4]]) % 100_000;
        if i > 0 {
            digits.push(' ');
        }
        digits.push_str(&format!("{n:05}"));
    }
    digits
}

#[derive(Clone, Debug)]
pub struct Contact {
    pub public: PublicIdentity,
    /// True once the safety number was compared or the QR was scanned in person.
    pub verified: bool,
    pub added_ms: u64,
}

/// The local address book. Only contacts can send you messages you will open.
#[derive(Default)]
pub struct ContactBook {
    contacts: HashMap<NodeId, Contact>,
}

impl ContactBook {
    pub fn add_card(&mut self, card: &ContactCard, verified: bool, now_ms: u64) -> NodeId {
        let id = card.public.node_id;
        self.contacts.insert(
            id,
            Contact {
                public: card.public.clone(),
                verified,
                added_ms: now_ms,
            },
        );
        id
    }
    pub fn get(&self, id: &NodeId) -> Option<&Contact> {
        self.contacts.get(id)
    }
    pub fn remove(&mut self, id: &NodeId) -> bool {
        self.contacts.remove(id).is_some()
    }
    pub fn len(&self) -> usize {
        self.contacts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.contacts.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = &Contact> {
        self.contacts.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_roundtrip() {
        let alex = Identity::generate("Alex");
        let s = alex.contact_card().encode();
        assert!(s.starts_with(CARD_PREFIX));
        let card = ContactCard::decode(&s).unwrap();
        assert_eq!(card.public, alex.public());
    }

    #[test]
    fn tampered_card_is_rejected() {
        let alex = Identity::generate("Alex");
        let s = alex.contact_card().encode();
        // Flip one hex digit inside the encryption key.
        let mut chars: Vec<char> = s.chars().collect();
        let i = CARD_PREFIX.len() + 70;
        chars[i] = if chars[i] == '0' { '1' } else { '0' };
        let bad: String = chars.into_iter().collect();
        assert!(ContactCard::decode(&bad).is_err());
    }

    #[test]
    fn secret_export_import() {
        let a = Identity::generate("Sam");
        let b = Identity::import_secret(&a.export_secret(), "Sam");
        assert_eq!(a.public(), b.public());
    }

    #[test]
    fn safety_numbers_match_on_both_sides() {
        let a = Identity::generate("A").public();
        let b = Identity::generate("B").public();
        let c = Identity::generate("C").public();
        assert_eq!(safety_number(&a, &b), safety_number(&b, &a));
        assert_ne!(safety_number(&a, &b), safety_number(&a, &c));
        assert_eq!(safety_number(&a, &b).replace(' ', "").len(), 60);
    }

    #[test]
    fn names_are_sanitised() {
        let id = Identity::generate("  Ra\u{0007}ni  ");
        assert_eq!(id.display_name(), "Rani");
        let long = Identity::generate(&"x".repeat(200));
        assert_eq!(long.display_name().len(), MAX_NAME_BYTES);
    }
}
