use thiserror::Error;

/// Errors shared across the LEAP crates.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum LeapError {
    #[error("malformed packet: {0}")]
    Malformed(&'static str),
    #[error("packet too large ({0} bytes)")]
    TooLarge(usize),
    #[error("unsupported protocol version {0}")]
    Version(u32),
    #[error("packet expired")]
    Expired,
    #[error("hop limit reached")]
    HopLimit,
    #[error("duplicate packet")]
    Duplicate,
    #[error("decode error: {0}")]
    Decode(String),
    #[error("crypto failure: {0}")]
    Crypto(&'static str),
    #[error("unknown contact")]
    UnknownContact,
    #[error("storage full")]
    StorageFull,
    #[error("rate limited")]
    RateLimited,
    #[error("io error: {0}")]
    Io(String),
}

impl From<prost::DecodeError> for LeapError {
    fn from(e: prost::DecodeError) -> Self {
        LeapError::Decode(e.to_string())
    }
}
