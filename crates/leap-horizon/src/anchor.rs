//! HORIZON Anchors: stationary relays an event can place at entrances, stages
//! and food courts. An anchor runs the same LEAP node as a phone with a
//! different profile; no anchor hardware has been built or tested yet.

#[derive(Clone, Copy, Debug)]
pub struct AnchorProfile {
    /// Relays for everyone, always (mains power, no battery floor).
    pub always_relay: bool,
    pub buffer_bytes: u64,
    /// Hosts rendezvous mailboxes for phones passing by.
    pub hosts_mailboxes: bool,
    /// Has a wired or Wi-Fi uplink and acts as a gateway.
    pub uplink: bool,
}

impl Default for AnchorProfile {
    fn default() -> Self {
        AnchorProfile {
            always_relay: true,
            buffer_bytes: 512 * 1024 * 1024,
            hosts_mailboxes: true,
            uplink: false,
        }
    }
}
