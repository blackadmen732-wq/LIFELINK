//! # SENTINEL
//!
//! Keeps the network healthy when it is crowded and keeps each phone in
//! control of what it contributes.
//!
//! * [`CrowdLevel`]: neighbour density bands that drive **LEAP Crowd Mode**.
//! * [`copy_budget`]: how many copies a new message may spray. Fewer copies in
//!   crowds (lots of opportunities, scarce airtime), more when sparse.
//! * [`ResourcePolicy`]: battery, storage and user settings decide whether this
//!   phone relays for others at all.
//! * [`TokenBucket`] and [`Sentinel`]: per-peer rate limiting and a strike
//!   system that temporarily ignores peers that send invalid packets.

use std::collections::HashMap;

use leap_core::{NodeId, Priority};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CrowdLevel {
    Sparse,
    Normal,
    Crowded,
    Extreme,
}

impl CrowdLevel {
    pub fn from_neighbors(n: usize) -> Self {
        match n {
            0..=3 => CrowdLevel::Sparse,
            4..=15 => CrowdLevel::Normal,
            16..=40 => CrowdLevel::Crowded,
            _ => CrowdLevel::Extreme,
        }
    }
}

/// Initial copy budget L for a new message (Pulse mode).
/// High text gets more copies than bulk media chunks because it is
/// small and latency matters; media leans on its preview tier instead.
pub fn copy_budget(level: CrowdLevel, priority: Priority) -> u32 {
    let base = match level {
        CrowdLevel::Sparse => 12,
        CrowdLevel::Normal => 8,
        CrowdLevel::Crowded => 5,
        CrowdLevel::Extreme => 3,
    };
    match priority {
        Priority::Control | Priority::High => base,
        Priority::Normal => (base * 3 / 4).max(2),
        Priority::Background | Priority::Bulk => (base / 2).max(2),
    }
}

/// The share of this phone's link capacity it offers to other people's traffic.
pub fn relay_share(level: CrowdLevel) -> f64 {
    match level {
        CrowdLevel::Sparse => 0.8,
        CrowdLevel::Normal => 0.6,
        CrowdLevel::Crowded => 0.4,
        CrowdLevel::Extreme => 0.3,
    }
}

/// What the user and the device allow.
#[derive(Clone, Copy, Debug)]
pub struct ResourcePolicy {
    pub battery: f64,
    pub charging: bool,
    /// User switch: "Help relay messages for others".
    pub relay_enabled: bool,
    /// LIFELINK Active Mode (concerts, festivals): relay even on lower battery.
    pub active_mode: bool,
    pub relay_storage_bytes: usize,
}

impl Default for ResourcePolicy {
    fn default() -> Self {
        ResourcePolicy {
            battery: 1.0,
            charging: false,
            relay_enabled: true,
            active_mode: false,
            relay_storage_bytes: 8 * 1024 * 1024,
        }
    }
}

impl ResourcePolicy {
    pub const LOW_BATTERY: f64 = 0.15;

    /// Should this phone accept other people's packets to carry?
    pub fn may_relay(&self) -> bool {
        if !self.relay_enabled {
            return false;
        }
        if self.charging {
            return true;
        }
        let floor = if self.active_mode {
            0.08
        } else {
            Self::LOW_BATTERY
        };
        self.battery >= floor
    }
}

/// Classic token bucket: `capacity` bytes burst, refilled at `rate_per_s`.
#[derive(Clone, Debug)]
pub struct TokenBucket {
    capacity: f64,
    tokens: f64,
    rate_per_ms: f64,
    last_ms: u64,
}

impl TokenBucket {
    pub fn new(capacity: u64, rate_per_s: u64, now_ms: u64) -> Self {
        TokenBucket {
            capacity: capacity as f64,
            tokens: capacity as f64,
            rate_per_ms: rate_per_s as f64 / 1000.0,
            last_ms: now_ms,
        }
    }
    pub fn try_take(&mut self, amount: u64, now_ms: u64) -> bool {
        let dt = now_ms.saturating_sub(self.last_ms) as f64;
        self.tokens = (self.tokens + dt * self.rate_per_ms).min(self.capacity);
        self.last_ms = now_ms;
        if self.tokens >= amount as f64 {
            self.tokens -= amount as f64;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Accept,
    RateLimited,
    Blocked,
}

#[derive(Clone, Copy, Debug)]
pub struct SentinelConfig {
    pub burst_bytes: u64,
    pub bytes_per_s: u64,
    pub strikes_to_block: u32,
    pub block_ms: u64,
}

impl Default for SentinelConfig {
    fn default() -> Self {
        SentinelConfig {
            burst_bytes: 2 * 1024 * 1024,
            bytes_per_s: 512 * 1024,
            strikes_to_block: 5,
            block_ms: 10 * 60 * 1000,
        }
    }
}

struct PeerState {
    bucket: TokenBucket,
    strikes: u32,
    blocked_until: u64,
}

/// Per-peer admission control for incoming traffic.
pub struct Sentinel {
    cfg: SentinelConfig,
    peers: HashMap<NodeId, PeerState>,
}

impl Sentinel {
    pub fn new(cfg: SentinelConfig) -> Self {
        Sentinel {
            cfg,
            peers: HashMap::new(),
        }
    }

    fn peer(&mut self, id: NodeId, now_ms: u64) -> &mut PeerState {
        let cfg = self.cfg;
        self.peers.entry(id).or_insert_with(|| PeerState {
            bucket: TokenBucket::new(cfg.burst_bytes, cfg.bytes_per_s, now_ms),
            strikes: 0,
            blocked_until: 0,
        })
    }

    pub fn admit(&mut self, from: NodeId, bytes: usize, now_ms: u64) -> Admission {
        let p = self.peer(from, now_ms);
        if p.blocked_until > now_ms {
            return Admission::Blocked;
        }
        if p.bucket.try_take(bytes as u64, now_ms) {
            Admission::Accept
        } else {
            Admission::RateLimited
        }
    }

    /// Record a malformed / forged / expired-on-arrival packet from `from`.
    pub fn strike(&mut self, from: NodeId, now_ms: u64) {
        let cfg = self.cfg;
        let p = self.peer(from, now_ms);
        p.strikes += 1;
        if p.strikes >= cfg.strikes_to_block {
            p.blocked_until = now_ms + cfg.block_ms;
            p.strikes = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crowd_mode_reduces_copies() {
        let sparse = copy_budget(CrowdLevel::from_neighbors(1), Priority::High);
        let crowd = copy_budget(CrowdLevel::from_neighbors(60), Priority::High);
        assert!(sparse > crowd);
        assert!(
            copy_budget(CrowdLevel::Normal, Priority::Bulk)
                < copy_budget(CrowdLevel::Normal, Priority::High)
        );
        assert!(copy_budget(CrowdLevel::Extreme, Priority::Bulk) >= 2);
    }

    #[test]
    fn battery_policy() {
        let mut p = ResourcePolicy {
            battery: 0.10,
            ..Default::default()
        };
        assert!(!p.may_relay());
        p.active_mode = true;
        assert!(p.may_relay());
        p.battery = 0.05;
        assert!(!p.may_relay());
        p.charging = true;
        assert!(p.may_relay());
        p.relay_enabled = false;
        assert!(!p.may_relay(), "the user's switch always wins");
    }

    #[test]
    fn rate_limit_and_block() {
        let cfg = SentinelConfig {
            burst_bytes: 1000,
            bytes_per_s: 1000,
            strikes_to_block: 3,
            block_ms: 5000,
        };
        let mut s = Sentinel::new(cfg);
        let peer = NodeId::from_index(9);
        assert_eq!(s.admit(peer, 800, 0), Admission::Accept);
        assert_eq!(s.admit(peer, 800, 0), Admission::RateLimited);
        assert_eq!(
            s.admit(peer, 800, 1000),
            Admission::Accept,
            "bucket refills"
        );
        for _ in 0..3 {
            s.strike(peer, 1000);
        }
        assert_eq!(s.admit(peer, 1, 2000), Admission::Blocked);
        assert_eq!(s.admit(peer, 1, 7000), Admission::Accept);
    }
}
