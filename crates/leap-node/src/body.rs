//! Encrypted message body and link-level frames.

use leap_core::{LeapError, Result};
use leap_media::{Chunk, MediaManifest};
use prost::Message;

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    Location { lat: f64, lon: f64, accuracy_m: f64 },
    MediaManifest(MediaManifest),
    MediaChunk(Chunk),
}

/// What AEGIS encrypts. The ack secret lives here, so only the recipient learns it.
#[derive(Clone, PartialEq, Message)]
pub struct Body {
    #[prost(uint32, tag = "1")]
    pub kind: u32,
    #[prost(string, tag = "2")]
    pub text: String,
    #[prost(bytes = "vec", tag = "3")]
    pub blob: Vec<u8>,
    #[prost(double, repeated, tag = "4")]
    pub numbers: Vec<f64>,
    #[prost(bytes = "vec", tag = "5")]
    pub ack_secret: Vec<u8>,
    #[prost(uint64, tag = "6")]
    pub sent_ms: u64,
}

impl Body {
    pub fn new(content: Content, ack_secret: [u8; 16], sent_ms: u64) -> Self {
        let mut b = Body {
            kind: 0,
            text: String::new(),
            blob: Vec::new(),
            numbers: Vec::new(),
            ack_secret: ack_secret.to_vec(),
            sent_ms,
        };
        match content {
            Content::Text(t) => b.text = t,
            Content::Location {
                lat,
                lon,
                accuracy_m,
            } => {
                b.kind = 1;
                b.numbers = vec![lat, lon, accuracy_m];
            }
            Content::MediaManifest(m) => {
                b.kind = 2;
                b.blob = m.encode_to_vec();
            }
            Content::MediaChunk(c) => {
                b.kind = 3;
                b.blob = c.encode_to_vec();
            }
        }
        b
    }

    pub fn content(&self) -> Result<Content> {
        Ok(match self.kind {
            0 => Content::Text(self.text.clone()),
            1 if self.numbers.len() == 3 => Content::Location {
                lat: self.numbers[0],
                lon: self.numbers[1],
                accuracy_m: self.numbers[2],
            },
            2 => Content::MediaManifest(MediaManifest::decode(self.blob.as_slice())?),
            3 => Content::MediaChunk(Chunk::decode(self.blob.as_slice())?),
            _ => return Err(LeapError::Malformed("body kind")),
        })
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct PeerEntry {
    #[prost(bytes = "vec", tag = "1")]
    pub node: Vec<u8>,
    #[prost(float, tag = "2")]
    pub p: f32,
}

#[derive(Clone, PartialEq, Message)]
pub struct Summary {
    #[prost(bytes = "vec", repeated, tag = "1")]
    pub holds: Vec<Vec<u8>>,
    #[prost(bytes = "vec", repeated, tag = "2")]
    pub acks: Vec<Vec<u8>>,
    #[prost(message, repeated, tag = "3")]
    pub predictability: Vec<PeerEntry>,
    #[prost(bytes = "vec", repeated, tag = "4")]
    pub neighbors: Vec<Vec<u8>>,
    #[prost(bool, tag = "5")]
    pub relay_willing: bool,
}

/// Everything sent over a link is one of these.
#[derive(Clone, PartialEq, Message)]
pub struct LinkFrame {
    #[prost(message, optional, tag = "1")]
    pub summary: Option<Summary>,
    #[prost(bytes = "vec", tag = "2")]
    pub packet: Vec<u8>,
}
