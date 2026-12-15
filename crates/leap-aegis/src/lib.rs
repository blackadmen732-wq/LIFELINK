//! # AEGIS
//!
//! End-to-end protection for every LEAP data packet. Relays carry ciphertext
//! they cannot read, cannot alter without detection, and cannot re-attribute.
//!
//! Construction (built only from audited RustCrypto / dalek primitives):
//!
//! 1. The sender makes a fresh **ephemeral X25519** key per message and does
//!    Diffie-Hellman with the recipient's static X25519 key.
//! 2. **HKDF-SHA256** turns the shared secret into a 256-bit key. The HKDF
//!    `info` binds the ephemeral key, the recipient's key and the sender's
//!    signing key, so the ciphertext only decrypts for that sender/recipient pair.
//! 3. **ChaCha20-Poly1305** encrypts the padded plaintext. The packet's
//!    immutable header ([`leap_core::Packet::aad`]) is the associated data, so
//!    relays cannot change the destination, expiry, priority or ack commitment.
//! 4. The sender **Ed25519**-signs the whole envelope, giving the recipient
//!    proof of who sent it.
//! 5. Plaintext is **padded** to fixed buckets so relays learn less from sizes.
//!
//! Known limits (documented in docs/DECISIONS.md): the recipient's long-term
//! key can decrypt stored past traffic (no ratchet yet), and `src`/`dst` are
//! visible to relays because routing needs them. A Double Ratchet with
//! prekeys and a hybrid X25519 + ML-KEM handshake are the planned upgrades.

pub mod at_rest;
mod padding;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use leap_core::{LeapError, MessageId, Result, SeenCache};
use leap_identity::{Identity, PublicIdentity};
use prost::Message;
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::Sha256;
use x25519_dalek::{EphemeralSecret, PublicKey as DhPublic};
use zeroize::Zeroizing;

pub use padding::{pad, unpad, PAD_BUCKETS};

const HKDF_SALT: &[u8] = b"LEAP-AEGIS-v1";
const SIG_CONTEXT: &[u8] = b"LEAP-AEGIS-SIG-v1";

/// Wire form of an encrypted payload.
#[derive(Clone, PartialEq, Message)]
pub struct Envelope {
    #[prost(bytes = "vec", tag = "1")]
    pub eph_pk: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pub nonce: Vec<u8>,
    #[prost(bytes = "vec", tag = "3")]
    pub ciphertext: Vec<u8>,
    #[prost(bytes = "vec", tag = "4")]
    pub signature: Vec<u8>,
}

fn derive_key(
    shared: &[u8; 32],
    eph_pk: &[u8; 32],
    recipient_dh: &[u8; 32],
    sender_sign: &[u8; 32],
) -> Zeroizing<[u8; 32]> {
    let hk = Hkdf::<Sha256>::new(Some(HKDF_SALT), shared);
    let mut info = Vec::with_capacity(96);
    info.extend_from_slice(eph_pk);
    info.extend_from_slice(recipient_dh);
    info.extend_from_slice(sender_sign);
    let mut okm = Zeroizing::new([0u8; 32]);
    hk.expand(&info, okm.as_mut())
        .expect("32 bytes is a valid HKDF length");
    okm
}

fn sig_transcript(aad: &[u8], eph_pk: &[u8], nonce: &[u8], ct: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(SIG_CONTEXT.len() + aad.len() + 44 + ct.len() + 12);
    v.extend_from_slice(SIG_CONTEXT);
    v.extend_from_slice(&(aad.len() as u32).to_be_bytes());
    v.extend_from_slice(aad);
    v.extend_from_slice(eph_pk);
    v.extend_from_slice(nonce);
    v.extend_from_slice(ct);
    v
}

/// Encrypt `plaintext` from `sender` to `recipient`, binding `aad`.
pub fn seal(
    sender: &Identity,
    recipient: &PublicIdentity,
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    let eph = EphemeralSecret::random_from_rng(OsRng);
    let eph_pk = DhPublic::from(&eph).to_bytes();
    let shared = eph.diffie_hellman(&recipient.dh_public());
    if !shared.was_contributory() {
        return Err(LeapError::Crypto("non-contributory key exchange"));
    }
    let key = derive_key(
        shared.as_bytes(),
        &eph_pk,
        &recipient.dh_pk,
        &sender.public().sign_pk,
    );
    let mut nonce = [0u8; 12];
    OsRng.fill_bytes(&mut nonce);
    let padded = Zeroizing::new(pad(plaintext));
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key.as_ref()));
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: &padded, aad })
        .map_err(|_| LeapError::Crypto("encrypt"))?;
    let signature = sender.sign(&sig_transcript(aad, &eph_pk, &nonce, &ciphertext));
    Ok(Envelope {
        eph_pk: eph_pk.to_vec(),
        nonce: nonce.to_vec(),
        ciphertext,
        signature: signature.to_vec(),
    }
    .encode_to_vec())
}

/// Verify and decrypt. Signature is checked first because it is the cheapest
/// way to reject forged traffic.
pub fn open(
    recipient: &Identity,
    sender: &PublicIdentity,
    aad: &[u8],
    envelope: &[u8],
) -> Result<Vec<u8>> {
    let env = Envelope::decode(envelope)?;
    let eph_pk: [u8; 32] = env
        .eph_pk
        .as_slice()
        .try_into()
        .map_err(|_| LeapError::Malformed("eph key"))?;
    let sig: [u8; 64] = env
        .signature
        .as_slice()
        .try_into()
        .map_err(|_| LeapError::Malformed("signature"))?;
    if env.nonce.len() != 12 {
        return Err(LeapError::Malformed("nonce"));
    }
    if !sender.verify(
        &sig_transcript(aad, &eph_pk, &env.nonce, &env.ciphertext),
        &sig,
    ) {
        return Err(LeapError::Crypto("bad signature"));
    }
    let shared = recipient
        .dh_secret()
        .diffie_hellman(&DhPublic::from(eph_pk));
    if !shared.was_contributory() {
        return Err(LeapError::Crypto("non-contributory key exchange"));
    }
    let my_dh = recipient.public().dh_pk;
    let key = derive_key(shared.as_bytes(), &eph_pk, &my_dh, &sender.sign_pk);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key.as_ref()));
    let padded = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(&env.nonce),
                Payload {
                    msg: &env.ciphertext,
                    aad,
                },
            )
            .map_err(|_| LeapError::Crypto("decrypt"))?,
    );
    unpad(&padded)
}

/// Rejects a message id the recipient has already accepted. Combined with
/// packet expiry this stops replayed packets from being shown twice.
pub struct ReplayGuard {
    seen: SeenCache,
}

impl ReplayGuard {
    pub fn new(capacity: usize) -> Self {
        ReplayGuard {
            seen: SeenCache::new(capacity),
        }
    }
    /// Returns `Ok` the first time, `Err(Duplicate)` afterwards.
    pub fn check(&mut self, id: MessageId, expires_ms: u64, now_ms: u64) -> Result<()> {
        if self.seen.insert(id, expires_ms, now_ms) {
            Ok(())
        } else {
            Err(LeapError::Duplicate)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Identity, Identity) {
        (Identity::generate("Alex"), Identity::generate("Sam"))
    }

    #[test]
    fn roundtrip() {
        let (a, b) = pair();
        let env = seal(&a, &b.public(), b"hdr", b"I'll meet you near the entrance.").unwrap();
        let pt = open(&b, &a.public(), b"hdr", &env).unwrap();
        assert_eq!(pt, b"I'll meet you near the entrance.");
    }

    #[test]
    fn relay_cannot_decrypt() {
        let (a, b) = pair();
        let relay = Identity::generate("Relay");
        let env = seal(&a, &b.public(), b"hdr", b"secret").unwrap();
        assert!(open(&relay, &a.public(), b"hdr", &env).is_err());
    }

    #[test]
    fn header_tampering_detected() {
        let (a, b) = pair();
        let env = seal(&a, &b.public(), b"dst=sam", b"secret").unwrap();
        assert!(open(&b, &a.public(), b"dst=eve", &env).is_err());
    }

    #[test]
    fn ciphertext_tampering_detected() {
        let (a, b) = pair();
        let env_bytes = seal(&a, &b.public(), b"h", b"secret").unwrap();
        let mut env = Envelope::decode(env_bytes.as_slice()).unwrap();
        env.ciphertext[3] ^= 1;
        assert!(open(&b, &a.public(), b"h", &env.encode_to_vec()).is_err());
    }

    #[test]
    fn impersonation_detected() {
        let (a, b) = pair();
        let mallory = Identity::generate("Mallory");
        // Mallory encrypts to Sam but claims to be Alex.
        let env = seal(&mallory, &b.public(), b"h", b"send money").unwrap();
        assert!(open(&b, &a.public(), b"h", &env).is_err());
    }

    #[test]
    fn re_signing_by_relay_fails() {
        // A relay strips Alex's signature and signs with its own key, hoping the
        // recipient accepts the message as coming from the relay.
        let (a, b) = pair();
        let relay = Identity::generate("Relay");
        let env_bytes = seal(&a, &b.public(), b"h", b"hello").unwrap();
        let mut env = Envelope::decode(env_bytes.as_slice()).unwrap();
        env.signature = relay
            .sign(&sig_transcript(
                b"h",
                &env.eph_pk,
                &env.nonce,
                &env.ciphertext,
            ))
            .to_vec();
        // Signature now verifies for "relay", but the key derivation binds Alex's key, so decryption fails.
        assert!(open(&b, &relay.public(), b"h", &env.encode_to_vec()).is_err());
    }

    #[test]
    fn padding_hides_exact_length() {
        let (a, b) = pair();
        let e1 = seal(&a, &b.public(), b"h", b"hi").unwrap();
        let e2 = seal(&a, &b.public(), b"h", b"a slightly longer message").unwrap();
        assert_eq!(e1.len(), e2.len());
    }

    #[test]
    fn replay_guard() {
        let mut g = ReplayGuard::new(100);
        let id = MessageId::random();
        assert!(g.check(id, 1000, 0).is_ok());
        assert_eq!(g.check(id, 1000, 10), Err(LeapError::Duplicate));
    }
}
