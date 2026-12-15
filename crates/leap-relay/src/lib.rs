//! # RELAY
//!
//! Decides, at every encounter between two phones, which buffered packets to
//! hand over and how many copies go with them.
//!
//! The same [`RoutingPolicy`] code runs inside the real node (`leap-node`)
//! and inside the simulator (`leap-simulator`), so simulated results measure
//! the actual decision logic, not a re-implementation of it.
//!
//! Policies included:
//!
//! | Policy | Idea | Source |
//! |---|---|---|
//! | [`Epidemic`] | Copy everything to everyone (flooding) | Vahdat & Becker, 2000 |
//! | [`SprayAndWait`] | Binary spray of L copies, then wait for the recipient | Spyropoulos et al., 2005 |
//! | [`Prophet`] | Copy to peers more likely to meet the recipient | RFC 6693 |
//! | [`LeapAdaptive`] | LEAP heuristic: the four modes combined, see below | this project |
//! | [`LeapCost`] | LEAP cost model: pick the action minimising J(a) | this project (research model) |
//!
//! None of the building blocks of `LeapAdaptive` is new on its own (the
//! project brief says so too). What LEAP adds is the combination: Direct and
//! Express shortcuts, a crowd-aware copy budget, predictability-weighted
//! spraying, a focus phase for the last copy, relay consent from SENTINEL,
//! verifiable acks that purge copies, and priority scheduling.

pub mod cost;
pub mod policy;
pub mod prophet;

pub use cost::{ActionCost, CostWeights, LeapCost};
pub use policy::{
    BufferPolicy, Decision, Epidemic, LeapAdaptive, LinkEstimate, MsgView, PeerView, Prophet,
    RoutingPolicy, SprayAndWait, Utility,
};
pub use prophet::{Predictability, ProphetParams};
