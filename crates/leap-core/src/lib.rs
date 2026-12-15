//! # leap-core
//!
//! The protocol primitives every other LEAP crate builds on:
//!
//! * [`NodeId`] / [`MessageId`]: fixed 16-byte identifiers.
//! * [`Packet`]: the on-air packet, encoded with Protocol Buffers (via `prost`).
//! * [`SeenCache`]: bounded duplicate suppression with expiry.
//! * [`Clock`]: injectable time so the same code runs on phones, in tests and in the simulator.
//!
//! Nothing in this crate touches a radio or a key. It is pure, deterministic logic.

pub mod error;
pub mod ids;
pub mod packet;
pub mod seen;
pub mod time;

pub use error::LeapError;
pub use ids::{MessageId, NodeId};
pub use packet::{
    AckBody, Mode, Packet, PacketKind, Priority, MAX_HOPS, MAX_LIFETIME_MS, MAX_PACKET_BYTES,
    MAX_PAYLOAD_BYTES, PROTOCOL_VERSION,
};
pub use seen::SeenCache;
pub use time::{Clock, ManualClock, SystemClock};

pub type Result<T> = std::result::Result<T, LeapError>;
