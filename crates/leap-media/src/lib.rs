//! # PRISM (leap-media)
//!
//! PRISM is the media-delivery part of VELOCITY. It has two layers:
//!
//! 1. **Progressive tiers** (this file): preview first, then optimised, then original.
//! 2. **PRISM Continuity** ([`continuity`]): erasure-coded blocks that survive
//!    lost links and departed carriers, with SHA-256 verification end to end.
//!
//!
//! Photos, voice notes and videos travel as independently transferable chunks.
//!
//! * **Progressive tiers.** The app encodes up to four versions (thumbnail,
//!   preview, optimised, original) with the phone's own codecs (JPEG/WebP,
//!   hardware video encoders, Opus). This crate orders transmission so the
//!   thumbnail arrives first and the recipient sees something immediately.
//! * **Per-chunk integrity.** The manifest lists a BLAKE3 hash per chunk, so a
//!   corrupted or malicious chunk is rejected on its own instead of spoiling
//!   the whole file, and chunks can be forwarded as soon as they arrive
//!   (cut-through) rather than after the whole file.
//! * **Resumable, selective recovery.** The receiver keeps a bitmap; after an
//!   interruption it asks only for missing ranges.
//!
//! The manifest travels inside an AEGIS-encrypted packet, so relays never see
//! the hashes, sizes per tier or file type.

pub mod continuity;

use leap_core::{LeapError, Priority, Result};
use prost::Message;

pub const DEFAULT_CHUNK_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, prost::Enumeration)]
#[repr(i32)]
pub enum Tier {
    Thumbnail = 0,
    Preview = 1,
    Optimized = 2,
    Original = 3,
}

impl Tier {
    /// Scheduling class: the first glimpse is interactive-ish, the rest is bulk.
    pub fn priority(self) -> Priority {
        match self {
            Tier::Thumbnail => Priority::Normal,
            Tier::Preview => Priority::Normal,
            Tier::Optimized | Tier::Original => Priority::Background,
        }
    }

    /// Scheduling class for a tier of a given media type: full-quality video
    /// goes to the Bulk lane so it never slows down photos or chat.
    pub fn priority_for(self, mime: &str) -> Priority {
        match self {
            Tier::Optimized | Tier::Original if mime.starts_with("video/") => Priority::Bulk,
            t => t.priority(),
        }
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct TierInfo {
    #[prost(enumeration = "Tier", tag = "1")]
    pub tier: i32,
    #[prost(uint64, tag = "2")]
    pub total_len: u64,
    #[prost(uint32, tag = "3")]
    pub chunk_size: u32,
    #[prost(bytes = "vec", repeated, tag = "4")]
    pub chunk_hashes: Vec<Vec<u8>>,
}

impl TierInfo {
    pub fn chunk_count(&self) -> usize {
        self.chunk_hashes.len()
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct MediaManifest {
    #[prost(bytes = "vec", tag = "1")]
    pub media_id: Vec<u8>,
    #[prost(string, tag = "2")]
    pub mime: String,
    #[prost(message, repeated, tag = "3")]
    pub tiers: Vec<TierInfo>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Chunk {
    #[prost(bytes = "vec", tag = "1")]
    pub media_id: Vec<u8>,
    #[prost(enumeration = "Tier", tag = "2")]
    pub tier: i32,
    #[prost(uint32, tag = "3")]
    pub index: u32,
    #[prost(bytes = "vec", tag = "4")]
    pub data: Vec<u8>,
}

fn chunk_hash(media_id: &[u8], tier: i32, index: u32, data: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("LEAP-MEDIA-v1 chunk");
    h.update(media_id);
    h.update(&tier.to_be_bytes());
    h.update(&index.to_be_bytes());
    h.update(data);
    *h.finalize().as_bytes()
}

/// Split the encoded tiers into chunks, in send order (lowest tier first).
pub fn build(
    media_id: [u8; 16],
    mime: &str,
    tiers: &[(Tier, &[u8])],
    chunk_size: usize,
) -> (MediaManifest, Vec<Chunk>) {
    let chunk_size = chunk_size.max(1);
    let mut sorted: Vec<&(Tier, &[u8])> = tiers.iter().collect();
    sorted.sort_by_key(|(t, _)| *t);
    let mut infos = Vec::new();
    let mut chunks = Vec::new();
    for (tier, data) in sorted {
        let mut hashes = Vec::new();
        for (i, piece) in data.chunks(chunk_size).enumerate() {
            hashes.push(chunk_hash(&media_id, *tier as i32, i as u32, piece).to_vec());
            chunks.push(Chunk {
                media_id: media_id.to_vec(),
                tier: *tier as i32,
                index: i as u32,
                data: piece.to_vec(),
            });
        }
        infos.push(TierInfo {
            tier: *tier as i32,
            total_len: data.len() as u64,
            chunk_size: chunk_size as u32,
            chunk_hashes: hashes,
        });
    }
    (
        MediaManifest {
            media_id: media_id.to_vec(),
            mime: mime.to_string(),
            tiers: infos,
        },
        chunks,
    )
}

/// Contiguous run of missing chunks `[start, end)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Accepted {
    New { tier_complete: bool },
    Duplicate,
}

struct TierState {
    info: TierInfo,
    have: Vec<bool>,
    data: Vec<Option<Vec<u8>>>,
    received: usize,
}

/// Receiver side: verifies, stores and reassembles chunks in any order.
pub struct Reassembler {
    manifest: MediaManifest,
    tiers: Vec<TierState>,
}

impl Reassembler {
    pub fn new(manifest: MediaManifest) -> Result<Self> {
        let mut tiers = Vec::new();
        for info in &manifest.tiers {
            let n = info.chunk_count();
            let expected = (info.total_len as usize).div_ceil(info.chunk_size.max(1) as usize);
            if n != expected || n > 100_000 {
                return Err(LeapError::Malformed("manifest chunk count"));
            }
            tiers.push(TierState {
                info: info.clone(),
                have: vec![false; n],
                data: vec![None; n],
                received: 0,
            });
        }
        Ok(Reassembler { manifest, tiers })
    }

    fn tier_state(&mut self, tier: i32) -> Result<&mut TierState> {
        self.tiers
            .iter_mut()
            .find(|t| t.info.tier == tier)
            .ok_or(LeapError::Malformed("unknown tier"))
    }

    pub fn accept(&mut self, chunk: &Chunk) -> Result<Accepted> {
        if chunk.media_id != self.manifest.media_id {
            return Err(LeapError::Malformed("media id"));
        }
        let media_id = self.manifest.media_id.clone();
        let t = self.tier_state(chunk.tier)?;
        let i = chunk.index as usize;
        if i >= t.have.len() {
            return Err(LeapError::Malformed("chunk index"));
        }
        if t.have[i] {
            return Ok(Accepted::Duplicate);
        }
        if chunk_hash(&media_id, chunk.tier, chunk.index, &chunk.data).as_slice()
            != t.info.chunk_hashes[i].as_slice()
        {
            return Err(LeapError::Crypto("chunk hash mismatch"));
        }
        t.have[i] = true;
        t.data[i] = Some(chunk.data.clone());
        t.received += 1;
        Ok(Accepted::New {
            tier_complete: t.received == t.have.len(),
        })
    }

    pub fn progress(&self, tier: Tier) -> f64 {
        self.tiers
            .iter()
            .find(|t| t.info.tier == tier as i32)
            .map(|t| {
                if t.have.is_empty() {
                    1.0
                } else {
                    t.received as f64 / t.have.len() as f64
                }
            })
            .unwrap_or(0.0)
    }

    /// Highest-quality tier that is complete, for the UI to display.
    pub fn best_complete(&self) -> Option<Tier> {
        self.tiers
            .iter()
            .filter(|t| t.received == t.have.len())
            .filter_map(|t| Tier::try_from(t.info.tier).ok())
            .max()
    }

    /// Missing chunks as compact ranges, for a selective-retransmission request.
    pub fn missing(&self, tier: Tier) -> Vec<Range> {
        let mut out = Vec::new();
        if let Some(t) = self.tiers.iter().find(|t| t.info.tier == tier as i32) {
            let mut start = None;
            for (i, h) in t.have.iter().enumerate() {
                match (h, start) {
                    (false, None) => start = Some(i as u32),
                    (true, Some(s)) => {
                        out.push(Range {
                            start: s,
                            end: i as u32,
                        });
                        start = None;
                    }
                    _ => {}
                }
            }
            if let Some(s) = start {
                out.push(Range {
                    start: s,
                    end: t.have.len() as u32,
                });
            }
        }
        out
    }

    pub fn assemble(&self, tier: Tier) -> Option<Vec<u8>> {
        let t = self.tiers.iter().find(|t| t.info.tier == tier as i32)?;
        if t.received != t.have.len() {
            return None;
        }
        let mut out = Vec::with_capacity(t.info.total_len as usize);
        for d in &t.data {
            out.extend_from_slice(d.as_ref()?);
        }
        Some(out)
    }

    /// Received-bitmap per tier, to persist and resume after a restart.
    pub fn checkpoint(&self) -> Vec<(Tier, Vec<bool>)> {
        self.tiers
            .iter()
            .filter_map(|t| {
                Tier::try_from(t.info.tier)
                    .ok()
                    .map(|tier| (tier, t.have.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let thumb: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        let preview: Vec<u8> = (0..300_000u32).map(|i| (i % 241) as u8).collect();
        let original: Vec<u8> = (0..4_000_000u32).map(|i| (i % 239) as u8).collect();
        (thumb, preview, original)
    }

    #[test]
    fn preview_first_ordering() {
        let (t, p, o) = photo();
        let (m, chunks) = build(
            [1; 16],
            "image/jpeg",
            &[
                (Tier::Original, &o),
                (Tier::Thumbnail, &t),
                (Tier::Preview, &p),
            ],
            DEFAULT_CHUNK_BYTES,
        );
        assert_eq!(m.tiers.len(), 3);
        assert_eq!(
            chunks[0].tier,
            Tier::Thumbnail as i32,
            "thumbnail goes first"
        );
        assert_eq!(chunks.len(), 1 + 10 + 123);
        let mut r = Reassembler::new(m).unwrap();
        assert_eq!(
            r.accept(&chunks[0]).unwrap(),
            Accepted::New {
                tier_complete: true
            }
        );
        assert_eq!(
            r.best_complete(),
            Some(Tier::Thumbnail),
            "user sees the thumbnail after one 20 KB chunk"
        );
    }

    #[test]
    fn out_of_order_resume_and_selective_recovery() {
        let (t, _, o) = photo();
        let (m, chunks) = build(
            [2; 16],
            "image/jpeg",
            &[(Tier::Thumbnail, &t), (Tier::Original, &o)],
            DEFAULT_CHUNK_BYTES,
        );
        let mut r = Reassembler::new(m).unwrap();
        // Connection drops after a scattered subset arrives (reverse order, every third chunk lost).
        for (i, c) in chunks.iter().enumerate().rev() {
            if i % 3 != 0 {
                r.accept(c).unwrap();
            }
        }
        let missing = r.missing(Tier::Original);
        assert!(!missing.is_empty());
        let missing_count: u32 = missing.iter().map(|g| g.end - g.start).sum();
        assert!(
            missing_count < 50,
            "only about a third is re-requested, not the whole 4 MB"
        );
        // Resume: deliver exactly the missing ones.
        for g in missing {
            for idx in g.start..g.end {
                let c = chunks
                    .iter()
                    .find(|c| c.tier == Tier::Original as i32 && c.index == idx)
                    .unwrap();
                r.accept(c).unwrap();
            }
        }
        let thumb_missing = r.missing(Tier::Thumbnail);
        for g in thumb_missing {
            for idx in g.start..g.end {
                r.accept(
                    chunks
                        .iter()
                        .find(|c| c.tier == 0 && c.index == idx)
                        .unwrap(),
                )
                .unwrap();
            }
        }
        assert_eq!(r.assemble(Tier::Original).unwrap(), o);
        assert_eq!(r.best_complete(), Some(Tier::Original));
    }

    #[test]
    fn corrupted_and_duplicate_chunks() {
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 253) as u8).collect();
        let (m, chunks) = build(
            [3; 16],
            "video/mp4",
            &[(Tier::Original, &data)],
            DEFAULT_CHUNK_BYTES,
        );
        let mut r = Reassembler::new(m).unwrap();
        let mut bad = chunks[1].clone();
        bad.data[0] ^= 0xff;
        assert!(r.accept(&bad).is_err());
        assert!(matches!(
            r.accept(&chunks[1]).unwrap(),
            Accepted::New { .. }
        ));
        assert_eq!(r.accept(&chunks[1]).unwrap(), Accepted::Duplicate);
        // A chunk cannot be moved to another index or another file.
        let mut moved = chunks[2].clone();
        moved.index = 0;
        assert!(r.accept(&moved).is_err());
    }

    #[test]
    fn hostile_manifest_rejected() {
        let mut m = build([4; 16], "x", &[(Tier::Original, &[1u8; 10])], 4).0;
        m.tiers[0].total_len = 1_000_000;
        assert!(Reassembler::new(m).is_err());
    }
}
