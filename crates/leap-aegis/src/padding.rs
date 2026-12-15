//! Length padding: a 4-byte length prefix, then zeros up to the next bucket.
//! Relays then only learn which bucket a message falls in, not its exact size.

use leap_core::{LeapError, Result};

pub const PAD_BUCKETS: [usize; 6] = [256, 1024, 4096, 16 * 1024, 64 * 1024, 256 * 1024];

pub fn pad(data: &[u8]) -> Vec<u8> {
    let need = data.len() + 4;
    let target = PAD_BUCKETS
        .iter()
        .copied()
        .find(|b| *b >= need)
        .unwrap_or(need);
    let mut out = Vec::with_capacity(target);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
    out.resize(target, 0);
    out
}

pub fn unpad(padded: &[u8]) -> Result<Vec<u8>> {
    if padded.len() < 4 {
        return Err(LeapError::Malformed("padding"));
    }
    let len = u32::from_be_bytes(padded[..4].try_into().unwrap()) as usize;
    if len > padded.len() - 4 {
        return Err(LeapError::Malformed("padding length"));
    }
    Ok(padded[4..4 + len].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buckets() {
        assert_eq!(pad(b"").len(), 256);
        assert_eq!(pad(&[1; 252]).len(), 256);
        assert_eq!(pad(&[1; 253]).len(), 1024);
        assert_eq!(unpad(&pad(b"abc")).unwrap(), b"abc");
        assert!(unpad(&[0, 0, 1, 0]).is_err());
    }
}
