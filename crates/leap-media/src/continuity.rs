//! # PRISM Continuity
//!
//! Separates a file from the connection carrying it. The file is cut into
//! stripes of `k` data blocks; each stripe gets `m` recovery blocks computed
//! with a systematic Reed-Solomon code over GF(2^8) (the audited
//! `reed-solomon-erasure` crate, not our own maths). **Any `k` of the `k + m`
//! blocks of a stripe rebuild it exactly**, so blocks can travel by different
//! people and routes, arrive in any order, and some can be lost for good.
//!
//! Pipeline used by the app (and the "Unbroken Image" demo):
//!
//! ```text
//! photo ─SHA-256─▶ fingerprint (inside the encrypted manifest)
//!   └─encrypt (AEGIS content key)─▶ ciphertext ─encode─▶ k+m blocks per stripe
//!         blocks travel independently ─▶ any k per stripe ─▶ ciphertext
//!   ─decrypt─▶ photo' ; release only if SHA-256(photo') == fingerprint
//! ```
//!
//! [`ObjectHeader::sha256`] also fingerprints the encoded bytes, so a
//! reconstruction that is wrong for any reason is refused before decryption.
//!
//! [`BlockInventory`] is a compact bitmap peers exchange at an encounter so
//! nobody resends a block the other already holds, and a receiver stops
//! asking for a stripe once it has any `k` of its blocks.
//!
//! Reed-Solomon was chosen over RaptorQ (RFC 6330) for phase 1: with 16+4
//! blocks per stripe the field arithmetic is cheap, recovery is exact with
//! exactly `k` blocks (RaptorQ needs slightly more on average), and the
//! implementation is small. RaptorQ is the better fit for very large objects
//! and is worth benchmarking against this later.

use leap_core::{LeapError, Result};
use prost::Message;
use reed_solomon_erasure::galois_8::ReedSolomon;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug)]
pub struct ContinuityParams {
    pub data_blocks: usize,
    pub recovery_blocks: usize,
    pub block_size: usize,
}

impl Default for ContinuityParams {
    /// 16 data + 4 recovery blocks of 16 KiB: tolerates losing any 4 of every 20
    /// for 25 % extra bytes. A starting point to tune in the simulator.
    fn default() -> Self {
        ContinuityParams {
            data_blocks: 16,
            recovery_blocks: 4,
            block_size: 16 * 1024,
        }
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct ObjectHeader {
    #[prost(bytes = "vec", tag = "1")]
    pub object_id: Vec<u8>,
    #[prost(uint64, tag = "2")]
    pub total_len: u64,
    #[prost(uint32, tag = "3")]
    pub block_size: u32,
    #[prost(uint32, tag = "4")]
    pub data_blocks: u32,
    #[prost(uint32, tag = "5")]
    pub recovery_blocks: u32,
    #[prost(uint32, tag = "6")]
    pub stripes: u32,
    /// SHA-256 of the encoded bytes.
    #[prost(bytes = "vec", tag = "7")]
    pub sha256: Vec<u8>,
}

impl ObjectHeader {
    pub fn blocks_per_stripe(&self) -> usize {
        (self.data_blocks + self.recovery_blocks) as usize
    }
    pub fn total_blocks(&self) -> usize {
        self.blocks_per_stripe() * self.stripes as usize
    }
    /// Global block number of (stripe, index), used by the inventory bitmap.
    pub fn block_no(&self, stripe: u32, index: u32) -> usize {
        stripe as usize * self.blocks_per_stripe() + index as usize
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Block {
    #[prost(bytes = "vec", tag = "1")]
    pub object_id: Vec<u8>,
    #[prost(uint32, tag = "2")]
    pub stripe: u32,
    /// 0..k are data blocks, k..k+m recovery blocks.
    #[prost(uint32, tag = "3")]
    pub index: u32,
    #[prost(bytes = "vec", tag = "4")]
    pub data: Vec<u8>,
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn rs(k: usize, m: usize) -> Result<ReedSolomon> {
    ReedSolomon::new(k, m).map_err(|_| LeapError::Malformed("erasure code parameters"))
}

/// Encode `payload` (normally already encrypted) into blocks.
pub fn encode(
    object_id: [u8; 16],
    payload: &[u8],
    p: ContinuityParams,
) -> Result<(ObjectHeader, Vec<Block>)> {
    if p.data_blocks == 0 || p.block_size == 0 || p.data_blocks + p.recovery_blocks > 256 {
        return Err(LeapError::Malformed("erasure code parameters"));
    }
    let stripe_bytes = p.data_blocks * p.block_size;
    let stripes = payload.len().div_ceil(stripe_bytes).max(1);
    let codec = rs(p.data_blocks, p.recovery_blocks)?;
    let header = ObjectHeader {
        object_id: object_id.to_vec(),
        total_len: payload.len() as u64,
        block_size: p.block_size as u32,
        data_blocks: p.data_blocks as u32,
        recovery_blocks: p.recovery_blocks as u32,
        stripes: stripes as u32,
        sha256: sha256(payload).to_vec(),
    };
    let mut blocks = Vec::with_capacity(stripes * (p.data_blocks + p.recovery_blocks));
    for s in 0..stripes {
        let start = s * stripe_bytes;
        let mut shards: Vec<Vec<u8>> = (0..p.data_blocks + p.recovery_blocks)
            .map(|i| {
                let mut b = vec![0u8; p.block_size];
                if i < p.data_blocks {
                    let from = (start + i * p.block_size).min(payload.len());
                    let to = (from + p.block_size).min(payload.len());
                    b[..to - from].copy_from_slice(&payload[from..to]);
                }
                b
            })
            .collect();
        if p.recovery_blocks > 0 {
            codec
                .encode(&mut shards)
                .map_err(|_| LeapError::Malformed("erasure encode"))?;
        }
        for (i, data) in shards.into_iter().enumerate() {
            blocks.push(Block {
                object_id: object_id.to_vec(),
                stripe: s as u32,
                index: i as u32,
                data,
            });
        }
    }
    Ok((header, blocks))
}

/// Compact "which blocks do I hold" bitmap, exchanged at encounters.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BlockInventory {
    bits: Vec<u64>,
    len: usize,
}

impl BlockInventory {
    pub fn new(len: usize) -> Self {
        BlockInventory {
            bits: vec![0; len.div_ceil(64)],
            len,
        }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn set(&mut self, i: usize) {
        if i < self.len {
            self.bits[i / 64] |= 1 << (i % 64);
        }
    }
    pub fn has(&self, i: usize) -> bool {
        i < self.len && self.bits[i / 64] & (1 << (i % 64)) != 0
    }
    pub fn count(&self) -> usize {
        self.bits.iter().map(|w| w.count_ones() as usize).sum()
    }
    /// Blocks I hold that `other` lacks: the only ones worth sending it.
    pub fn missing_in(&self, other: &BlockInventory) -> Vec<usize> {
        (0..self.len)
            .filter(|&i| self.has(i) && !other.has(i))
            .collect()
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = (self.len as u32).to_le_bytes().to_vec();
        for w in &self.bits {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out
    }
    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        if b.len() < 4 {
            return Err(LeapError::Malformed("inventory"));
        }
        let len = u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
        if len > 1 << 24 || b.len() != 4 + len.div_ceil(64) * 8 {
            return Err(LeapError::Malformed("inventory"));
        }
        let bits = b[4..]
            .chunks_exact(8)
            .map(|c| u64::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let inv = BlockInventory { bits, len };
        // Reject set bits beyond len.
        if (len..inv.bits.len() * 64).any(|i| inv.bits[i / 64] & (1 << (i % 64)) != 0) {
            return Err(LeapError::Malformed("inventory"));
        }
        Ok(inv)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockAccepted {
    New {
        stripe_recoverable: bool,
    },
    /// Already held, or the stripe already had k blocks.
    NotNeeded,
}

/// Receiver side: collects blocks until every stripe has any `k`.
pub struct Reconstructor {
    header: ObjectHeader,
    shards: Vec<Vec<Option<Vec<u8>>>>,
    have: Vec<usize>,
    inventory: BlockInventory,
}

impl Reconstructor {
    pub fn new(header: ObjectHeader) -> Result<Self> {
        let k = header.data_blocks as usize;
        let n = header.blocks_per_stripe();
        let stripe_bytes = k as u64 * header.block_size as u64;
        if k == 0
            || n > 256
            || header.block_size == 0
            || header.block_size > 1 << 20
            || header.object_id.len() != 16
            || header.sha256.len() != 32
            || header.stripes as u64 != header.total_len.div_ceil(stripe_bytes).max(1)
            || header.total_len > 4 << 30
        {
            return Err(LeapError::Malformed("object header"));
        }
        let stripes = header.stripes as usize;
        Ok(Reconstructor {
            inventory: BlockInventory::new(header.total_blocks()),
            shards: vec![vec![None; n]; stripes],
            have: vec![0; stripes],
            header,
        })
    }

    pub fn header(&self) -> &ObjectHeader {
        &self.header
    }
    pub fn inventory(&self) -> &BlockInventory {
        &self.inventory
    }

    pub fn accept(&mut self, b: &Block) -> Result<BlockAccepted> {
        let k = self.header.data_blocks as usize;
        if b.object_id != self.header.object_id
            || b.stripe >= self.header.stripes
            || b.index as usize >= self.header.blocks_per_stripe()
            || b.data.len() != self.header.block_size as usize
        {
            return Err(LeapError::Malformed("block"));
        }
        let (s, i) = (b.stripe as usize, b.index as usize);
        if self.shards[s][i].is_some() || self.have[s] >= k {
            return Ok(BlockAccepted::NotNeeded);
        }
        self.shards[s][i] = Some(b.data.clone());
        self.have[s] += 1;
        self.inventory.set(self.header.block_no(b.stripe, b.index));
        Ok(BlockAccepted::New {
            stripe_recoverable: self.have[s] >= k,
        })
    }

    /// Does the receiver still want blocks of this stripe?
    pub fn wants(&self, stripe: u32) -> bool {
        self.have
            .get(stripe as usize)
            .is_some_and(|h| *h < self.header.data_blocks as usize)
    }

    pub fn is_recoverable(&self) -> bool {
        let k = self.header.data_blocks as usize;
        self.have.iter().all(|h| *h >= k)
    }

    /// Fraction of the needed blocks held (1.0 = reconstructable).
    pub fn progress(&self) -> f64 {
        let k = self.header.data_blocks as usize;
        let got: usize = self.have.iter().map(|h| (*h).min(k)).sum();
        got as f64 / (k * self.have.len()) as f64
    }

    /// Rebuild the exact bytes and verify their SHA-256. Never returns
    /// unverified data.
    pub fn reconstruct(&self) -> Result<Vec<u8>> {
        if !self.is_recoverable() {
            return Err(LeapError::Malformed("not enough blocks yet"));
        }
        let k = self.header.data_blocks as usize;
        let m = self.header.recovery_blocks as usize;
        let mut out = Vec::with_capacity(self.header.total_len as usize);
        for stripe in &self.shards {
            let mut shards = stripe.clone();
            if shards[..k].iter().any(|s| s.is_none()) {
                rs(k, m)?
                    .reconstruct_data(&mut shards)
                    .map_err(|_| LeapError::Crypto("erasure decode"))?;
            }
            for s in shards.into_iter().take(k) {
                out.extend_from_slice(&s.expect("data shard present after reconstruction"));
            }
        }
        out.truncate(self.header.total_len as usize);
        if sha256(&out).as_slice() != self.header.sha256.as_slice() {
            return Err(LeapError::Crypto("SHA-256 mismatch after reconstruction"));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{seq::SliceRandom, RngCore, SeedableRng};
    use rand_chacha::ChaCha20Rng;

    fn data(len: usize) -> Vec<u8> {
        let mut v = vec![0u8; len];
        ChaCha20Rng::seed_from_u64(7).fill_bytes(&mut v);
        v
    }

    #[test]
    fn any_k_of_each_stripe_rebuilds_exactly() {
        let photo = data(5 * 1024 * 1024 + 123);
        let (h, blocks) = encode([1; 16], &photo, ContinuityParams::default()).unwrap();
        assert_eq!(h.stripes, 21);
        let mut rng = ChaCha20Rng::seed_from_u64(1);
        let mut r = Reconstructor::new(h.clone()).unwrap();
        // For every stripe, lose 4 random blocks of the 20 (data or recovery).
        for s in 0..h.stripes {
            let mut idx: Vec<u32> = (0..20).collect();
            idx.shuffle(&mut rng);
            for i in &idx[..16] {
                let b = &blocks[h.block_no(s, *i)];
                r.accept(b).unwrap();
            }
        }
        assert!(r.is_recoverable());
        let out = r.reconstruct().unwrap();
        assert_eq!(sha256(&out), sha256(&photo));
        assert_eq!(out, photo);
    }

    #[test]
    fn too_many_losses_is_not_recoverable() {
        let (h, blocks) = encode([2; 16], &data(300_000), ContinuityParams::default()).unwrap();
        let mut r = Reconstructor::new(h).unwrap();
        for b in blocks.iter().take(15) {
            r.accept(b).unwrap();
        }
        assert!(!r.is_recoverable());
        assert!(r.reconstruct().is_err());
    }

    #[test]
    fn tampered_block_is_refused_by_hash() {
        let photo = data(200_000);
        let (h, mut blocks) = encode([3; 16], &photo, ContinuityParams::default()).unwrap();
        blocks[2].data[10] ^= 1;
        let mut r = Reconstructor::new(h).unwrap();
        for b in &blocks[..16] {
            r.accept(b).unwrap();
        }
        assert!(matches!(r.reconstruct(), Err(LeapError::Crypto(_))));
    }

    #[test]
    fn stops_wanting_a_stripe_at_k_blocks() {
        let (h, blocks) = encode([4; 16], &data(100_000), ContinuityParams::default()).unwrap();
        let mut r = Reconstructor::new(h).unwrap();
        for b in &blocks[4..20] {
            assert!(matches!(r.accept(b).unwrap(), BlockAccepted::New { .. }));
        }
        assert!(!r.wants(0));
        assert_eq!(r.accept(&blocks[0]).unwrap(), BlockAccepted::NotNeeded);
        assert_eq!(r.reconstruct().unwrap().len(), 100_000);
    }

    #[test]
    fn inventory_exchange_avoids_resending() {
        let mut a = BlockInventory::new(100);
        let mut b = BlockInventory::new(100);
        for i in 0..60 {
            a.set(i);
        }
        for i in 40..100 {
            b.set(i);
        }
        let b2 = BlockInventory::from_bytes(&b.to_bytes()).unwrap();
        assert_eq!(b, b2);
        assert_eq!(a.missing_in(&b2), (0..40).collect::<Vec<_>>());
        assert!(BlockInventory::from_bytes(&[1, 0, 0, 0]).is_err());
    }
}
