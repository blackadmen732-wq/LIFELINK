//! Encryption for data stored on the phone (used by VAULT).
//!
//! The 32-byte storage key should come from the platform keystore (Android
//! Keystore / iOS Keychain). Each record gets a random 96-bit nonce.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use leap_core::{LeapError, Result};
use rand::rngs::OsRng;
use rand::RngCore;
use zeroize::Zeroizing;

pub struct StorageKey(Zeroizing<[u8; 32]>);

impl StorageKey {
    pub fn generate() -> Self {
        let mut k = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(k.as_mut());
        StorageKey(k)
    }
    pub fn from_bytes(b: [u8; 32]) -> Self {
        StorageKey(Zeroizing::new(b))
    }
    pub fn to_bytes(&self) -> [u8; 32] {
        *self.0
    }

    /// Output = nonce (12) || ciphertext+tag.
    pub fn seal(&self, aad: &[u8], data: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut nonce);
        let c = ChaCha20Poly1305::new(Key::from_slice(self.0.as_ref()));
        let ct = c
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: data, aad })
            .map_err(|_| LeapError::Crypto("at-rest encrypt"))?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ct);
        Ok(out)
    }

    pub fn open(&self, aad: &[u8], blob: &[u8]) -> Result<Vec<u8>> {
        if blob.len() < 12 + 16 {
            return Err(LeapError::Malformed("at-rest blob"));
        }
        let c = ChaCha20Poly1305::new(Key::from_slice(self.0.as_ref()));
        c.decrypt(
            Nonce::from_slice(&blob[..12]),
            Payload {
                msg: &blob[12..],
                aad,
            },
        )
        .map_err(|_| LeapError::Crypto("at-rest decrypt"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_and_wrong_key() {
        let k = StorageKey::generate();
        let blob = k.seal(b"vault", b"stored packet").unwrap();
        assert_eq!(k.open(b"vault", &blob).unwrap(), b"stored packet");
        assert!(StorageKey::generate().open(b"vault", &blob).is_err());
        assert!(k.open(b"other", &blob).is_err());
    }
}
