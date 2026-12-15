//! Length-prefixed framing for stream links (Bluetooth sockets, TCP on Wi-Fi).
//! 4-byte big-endian length, then the bytes. A decoder rejects any frame
//! larger than `max` before allocating, so a peer cannot exhaust memory.

use leap_core::{LeapError, Result};

pub fn encode(frame: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(frame.len() + 4);
    out.extend_from_slice(&(frame.len() as u32).to_be_bytes());
    out.extend_from_slice(frame);
    out
}

/// Incremental decoder: feed bytes as they arrive, take whole frames out.
pub struct FrameDecoder {
    buf: Vec<u8>,
    max: usize,
}

impl FrameDecoder {
    pub fn new(max: usize) -> Self {
        FrameDecoder {
            buf: Vec::new(),
            max,
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            if self.buf.len() < 4 {
                break;
            }
            let len = u32::from_be_bytes(self.buf[..4].try_into().unwrap()) as usize;
            if len > self.max {
                self.buf.clear();
                return Err(LeapError::TooLarge(len));
            }
            if self.buf.len() < 4 + len {
                break;
            }
            out.push(self.buf[4..4 + len].to_vec());
            self.buf.drain(..4 + len);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_and_joined_frames() {
        let mut wire = encode(b"hello");
        wire.extend(encode(b"world!"));
        let mut d = FrameDecoder::new(1024);
        assert!(d.push(&wire[..3]).unwrap().is_empty());
        let frames = d.push(&wire[3..]).unwrap();
        assert_eq!(frames, vec![b"hello".to_vec(), b"world!".to_vec()]);
    }
    #[test]
    fn oversize_rejected() {
        let mut d = FrameDecoder::new(10);
        assert!(d.push(&encode(&[0; 11])).is_err());
    }
}
