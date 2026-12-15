//! # HORIZON
//!
//! Phone-to-phone radio range is set by physics, not software. HORIZON
//! extends *effective* coverage by combining every path that exists:
//!
//! | Part | What it does | Phase-1 status |
//! |---|---|---|
//! | Mesh | multi-hop and store-carry-forward between phones | done in LEAP (relay, vault) |
//! | [`density`] | how many active peers a venue will have | model + tests |
//! | [`gateway`] | a participating phone with internet forwards *encrypted LEAP packets* (never general traffic), within limits its owner set once | policy + ledger + tests; no server yet |
//! | [`rendezvous`] | sender and recipient meet at a mailbox address only they can compute, so a gateway or anchor can hold mail for someone who is offline | addressing + in-memory mailbox + tests |
//! | [`racing`] | try at most two routes when it pays off; the first authenticated ack wins, the other attempt is cancelled | logic + tests |
//! | [`anchor`] | stationary, mains-powered relays at venues | profile only (hardware not built) |
//! | Long range (LoRa) | external radio for tiny messages | not started |
//!
//! Nothing here lets LIFELINK bypass a Wi-Fi password, a hotspot login or
//! another phone's settings: a gateway only exists where its owner enabled it.

pub mod anchor;
pub mod density;
pub mod gateway;
pub mod racing;
pub mod rendezvous;

pub use anchor::AnchorProfile;
pub use density::DensityModel;
pub use gateway::{GatewayDecision, GatewayLedger, GatewayPolicy};
pub use racing::{RouteKind, RouteOption, RouteRace};
pub use rendezvous::{MailboxAddress, MailboxStore};
