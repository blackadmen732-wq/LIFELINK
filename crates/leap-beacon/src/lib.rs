//! # BEACON
//!
//! Finds nearby LIFELINK devices and keeps a live picture of the neighbourhood.
//!
//! **Privacy.** A naive beacon that broadcasts a fixed id turns every phone
//! into a tracking tag. BEACON broadcasts a *rotating token* instead:
//! `token = BLAKE3-keyed(beacon_key, epoch)[..16]`, with a new epoch every
//! 15 minutes. Strangers see unlinkable random values. Contacts, who received
//! the beacon key when they scanned each other's QR code, can recognise each
//! other and switch to Direct mode. Relaying between strangers works after a
//! connection is opened, without either side learning the other's contacts.
//!
//! The [`NeighborTable`] tracks who is in range, a smoothed signal strength,
//! which links each neighbour offers and their advertised load. Its size is
//! the density signal SENTINEL uses for Crowd Mode.

use std::collections::HashMap;

use leap_core::NodeId;
use leap_transport::LinkKind;

pub const EPOCH_MS: u64 = 15 * 60 * 1000;

/// Secret shared with contacts that lets them recognise this device's beacons.
#[derive(Clone)]
pub struct BeaconKey(pub [u8; 32]);

impl BeaconKey {
    pub fn generate() -> Self {
        BeaconKey(*blake3::hash(&leap_core::MessageId::random().0).as_bytes())
    }
    pub fn token(&self, now_ms: u64) -> [u8; 16] {
        token_for_epoch(&self.0, now_ms / EPOCH_MS)
    }
}

fn token_for_epoch(key: &[u8; 32], epoch: u64) -> [u8; 16] {
    let mut h = blake3::Hasher::new_keyed(key);
    h.update(b"LEAP-BEACON-v1");
    h.update(&epoch.to_be_bytes());
    let mut out = [0u8; 16];
    out.copy_from_slice(&h.finalize().as_bytes()[..16]);
    out
}

/// Recognises contacts' beacons. Checks the current and adjacent epochs to
/// tolerate clock skew between phones.
#[derive(Default)]
pub struct Recognizer {
    keys: HashMap<NodeId, [u8; 32]>,
}

impl Recognizer {
    pub fn add(&mut self, contact: NodeId, key: &BeaconKey) {
        self.keys.insert(contact, key.0);
    }
    pub fn identify(&self, token: &[u8; 16], now_ms: u64) -> Option<NodeId> {
        let e = now_ms / EPOCH_MS;
        for (id, key) in &self.keys {
            for epoch in [e.saturating_sub(1), e, e + 1] {
                if &token_for_epoch(key, epoch) == token {
                    return Some(*id);
                }
            }
        }
        None
    }
}

/// What a device advertises in its beacon (fits in a BLE advertisement).
#[derive(Clone, Debug, PartialEq)]
pub struct Beacon {
    pub token: [u8; 16],
    pub links: Vec<LinkKind>,
    /// Willing to relay for strangers right now (battery, user setting).
    pub relay_willing: bool,
    /// 0 = idle, 255 = saturated. Lets neighbours route around busy phones.
    pub load: u8,
}

#[derive(Clone, Debug)]
pub struct Neighbor {
    pub id: NodeId,
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
    /// Exponentially smoothed RSSI in dBm.
    pub rssi_dbm: f64,
    pub links: Vec<LinkKind>,
    pub relay_willing: bool,
    pub load: u8,
}

pub struct NeighborTable {
    stale_after_ms: u64,
    smoothing: f64,
    neighbors: HashMap<NodeId, Neighbor>,
}

impl NeighborTable {
    pub fn new(stale_after_ms: u64) -> Self {
        NeighborTable {
            stale_after_ms,
            smoothing: 0.3,
            neighbors: HashMap::new(),
        }
    }

    /// Record a sighting. Returns `true` if this is a new encounter (the
    /// neighbour was not already in range), which drives PRoPHET updates.
    pub fn observe(
        &mut self,
        id: NodeId,
        rssi_dbm: f64,
        beacon: Option<&Beacon>,
        now_ms: u64,
    ) -> bool {
        let alpha = self.smoothing;
        let mut new_encounter = false;
        let n = self.neighbors.entry(id).or_insert_with(|| {
            new_encounter = true;
            Neighbor {
                id,
                first_seen_ms: now_ms,
                last_seen_ms: now_ms,
                rssi_dbm,
                links: vec![LinkKind::BleControl],
                relay_willing: true,
                load: 0,
            }
        });
        if !new_encounter {
            n.rssi_dbm = alpha * rssi_dbm + (1.0 - alpha) * n.rssi_dbm;
        }
        n.last_seen_ms = now_ms;
        if let Some(b) = beacon {
            n.links = b.links.clone();
            n.relay_willing = b.relay_willing;
            n.load = b.load;
        }
        new_encounter
    }

    /// Drop neighbours not heard from recently; returns the ones that left.
    pub fn expire(&mut self, now_ms: u64) -> Vec<NodeId> {
        let stale = self.stale_after_ms;
        let gone: Vec<NodeId> = self
            .neighbors
            .values()
            .filter(|n| now_ms.saturating_sub(n.last_seen_ms) > stale)
            .map(|n| n.id)
            .collect();
        for id in &gone {
            self.neighbors.remove(id);
        }
        gone
    }

    pub fn get(&self, id: &NodeId) -> Option<&Neighbor> {
        self.neighbors.get(id)
    }
    pub fn contains(&self, id: &NodeId) -> bool {
        self.neighbors.contains_key(id)
    }
    pub fn count(&self) -> usize {
        self.neighbors.len()
    }
    pub fn ids(&self) -> Vec<NodeId> {
        let mut v: Vec<_> = self.neighbors.keys().copied().collect();
        v.sort();
        v
    }
    /// Neighbours ordered best-first for relaying: willing, lightly loaded, strong signal.
    pub fn ranked_relays(&self) -> Vec<&Neighbor> {
        let mut v: Vec<&Neighbor> = self
            .neighbors
            .values()
            .filter(|n| n.relay_willing)
            .collect();
        v.sort_by(|a, b| {
            let sa = a.rssi_dbm - a.load as f64 * 0.1;
            let sb = b.rssi_dbm - b.load as f64 * 0.1;
            sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
        });
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_rotate_and_are_recognised_by_contacts_only() {
        let key = BeaconKey::generate();
        let t0 = key.token(0);
        let t1 = key.token(EPOCH_MS);
        assert_ne!(t0, t1, "token must rotate every epoch");
        let me = NodeId::from_index(7);
        let mut friend = Recognizer::default();
        friend.add(me, &key);
        assert_eq!(friend.identify(&t1, EPOCH_MS + 10), Some(me));
        assert_eq!(
            friend.identify(&t1, 2 * EPOCH_MS),
            Some(me),
            "one epoch of skew tolerated"
        );
        let stranger = Recognizer::default();
        assert_eq!(stranger.identify(&t1, EPOCH_MS), None);
    }

    #[test]
    fn neighbor_lifecycle() {
        let mut t = NeighborTable::new(10_000);
        let a = NodeId::from_index(1);
        assert!(t.observe(a, -60.0, None, 0));
        assert!(!t.observe(a, -80.0, None, 1_000));
        let rssi = t.get(&a).unwrap().rssi_dbm;
        assert!(
            rssi < -60.0 && rssi > -80.0,
            "smoothed, not jumping: {rssi}"
        );
        assert!(t.expire(5_000).is_empty());
        assert_eq!(t.expire(20_000), vec![a]);
        assert_eq!(t.count(), 0);
    }

    #[test]
    fn ranking_prefers_idle_strong_willing() {
        let mut t = NeighborTable::new(10_000);
        let (a, b, c) = (
            NodeId::from_index(1),
            NodeId::from_index(2),
            NodeId::from_index(3),
        );
        let beacon = |willing, load| Beacon {
            token: [0; 16],
            links: vec![],
            relay_willing: willing,
            load,
        };
        t.observe(a, -70.0, Some(&beacon(true, 0)), 0);
        t.observe(b, -50.0, Some(&beacon(true, 250)), 0);
        t.observe(c, -40.0, Some(&beacon(false, 0)), 0);
        let ranked: Vec<_> = t.ranked_relays().iter().map(|n| n.id).collect();
        assert_eq!(ranked, vec![a, b]);
    }
}
