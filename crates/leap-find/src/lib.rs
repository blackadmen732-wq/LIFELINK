//! # FIND
//!
//! Helps two friends reach each other in a crowd, in four layers:
//!
//! 1. **Geo**: shared coordinates (relayed end-to-end encrypted through LEAP)
//!    give distance and compass bearing to the approximate area.
//! 2. **Nearby**: the friend's beacon is heard; Bluetooth RSSI tells you
//!    "getting warmer / colder".
//! 3. **Precision**: UWB, Bluetooth Channel Sounding or Wi-Fi RTT ranging,
//!    where both phones support it.
//! 4. **Fusion**: VECTOR combines whatever is available into one estimate.
//!
//! **Privacy rules enforced here**, not left to the UI: sharing needs an
//! explicit [`ShareGrant`] per friend, every grant expires, can be revoked
//! instantly, and only the latest position is kept (no history).

use std::collections::HashMap;

use leap_core::NodeId;
use leap_vector::{ConfidenceLevel, PathLossModel, RangeFilter, Source};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeoPoint {
    pub lat: f64,
    pub lon: f64,
    pub accuracy_m: f64,
    pub at_ms: u64,
}

const EARTH_RADIUS_M: f64 = 6_371_008.8;

/// Great-circle distance in metres (haversine).
pub fn haversine_m(a: &GeoPoint, b: &GeoPoint) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dp = p2 - p1;
    let dl = (b.lon - a.lon).to_radians();
    let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * h.sqrt().asin()
}

/// Initial compass bearing from `a` to `b`, degrees clockwise from north.
pub fn bearing_deg(a: &GeoPoint, b: &GeoPoint) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dl = (b.lon - a.lon).to_radians();
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    y.atan2(x).to_degrees().rem_euclid(360.0)
}

/// Plain-language direction relative to where the user is facing.
pub fn relative_direction(target_bearing: f64, heading: f64) -> &'static str {
    let rel = (target_bearing - heading + 540.0).rem_euclid(360.0) - 180.0;
    match rel {
        r if r.abs() <= 15.0 => "ahead",
        r if (15.0..=60.0).contains(&r) => "ahead and slightly right",
        r if (-60.0..=-15.0).contains(&r) => "ahead and slightly left",
        r if (60.0..=120.0).contains(&r) => "to your right",
        r if (-120.0..=-60.0).contains(&r) => "to your left",
        _ => "behind you",
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ShareGrant {
    pub friend: NodeId,
    pub granted_ms: u64,
    pub expires_ms: u64,
    pub revoked: bool,
}

impl ShareGrant {
    pub fn active(&self, now_ms: u64) -> bool {
        !self.revoked && now_ms < self.expires_ms
    }
}

/// Which layer FIND is guiding with right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Geo,
    Nearby,
    Precision,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Capabilities {
    pub uwb: bool,
    pub channel_sounding: bool,
    pub wifi_rtt: bool,
}

#[derive(Clone, Debug)]
pub struct Guidance {
    pub layer: Layer,
    pub distance_m: f64,
    pub sigma_m: f64,
    pub direction: Option<&'static str>,
    pub confidence: ConfidenceLevel,
}

struct Tracked {
    latest: Option<GeoPoint>,
    range: RangeFilter,
    radio_seen_ms: Option<u64>,
    precise_seen_ms: Option<u64>,
}

/// Session state for finding friends.
pub struct Finder {
    /// Grants *I* gave: who may see my location.
    outgoing: HashMap<NodeId, ShareGrant>,
    /// Friends who shared with me, and what I know about them.
    incoming: HashMap<NodeId, (ShareGrant, Tracked)>,
    pub caps: Capabilities,
}

impl Finder {
    pub fn new(caps: Capabilities) -> Self {
        Finder {
            outgoing: HashMap::new(),
            incoming: HashMap::new(),
            caps,
        }
    }

    /// The user explicitly shares their location with `friend` for `duration_ms`.
    pub fn grant(&mut self, friend: NodeId, now_ms: u64, duration_ms: u64) -> ShareGrant {
        let g = ShareGrant {
            friend,
            granted_ms: now_ms,
            expires_ms: now_ms + duration_ms.min(24 * 3600 * 1000),
            revoked: false,
        };
        self.outgoing.insert(friend, g);
        g
    }

    pub fn revoke(&mut self, friend: &NodeId) {
        if let Some(g) = self.outgoing.get_mut(friend) {
            g.revoked = true;
        }
    }

    /// Friends my phone may currently send location updates to.
    pub fn may_share_with(&self, friend: &NodeId, now_ms: u64) -> bool {
        self.outgoing
            .get(friend)
            .map(|g| g.active(now_ms))
            .unwrap_or(false)
    }

    /// A friend's grant arrived (through an encrypted LEAP message).
    pub fn accept_grant(&mut self, grant: ShareGrant, from: NodeId) {
        self.incoming.insert(
            from,
            (
                grant,
                Tracked {
                    latest: None,
                    range: RangeFilter::new(PathLossModel::default()),
                    radio_seen_ms: None,
                    precise_seen_ms: None,
                },
            ),
        );
    }

    /// The friend revoked or the grant expired: forget everything about them.
    pub fn drop_friend(&mut self, from: &NodeId) {
        self.incoming.remove(from);
    }

    fn tracked(&mut self, from: &NodeId, now_ms: u64) -> Option<&mut Tracked> {
        let expired = self
            .incoming
            .get(from)
            .map(|(g, _)| !g.active(now_ms))
            .unwrap_or(false);
        if expired {
            self.incoming.remove(from);
            return None;
        }
        self.incoming.get_mut(from).map(|(_, t)| t)
    }

    /// A location update from a friend. Ignored without a valid grant. Only the latest is kept.
    pub fn on_location(&mut self, from: &NodeId, p: GeoPoint, now_ms: u64) -> bool {
        match self.tracked(from, now_ms) {
            Some(t) => {
                if t.latest.map(|old| p.at_ms > old.at_ms).unwrap_or(true) {
                    t.latest = Some(p);
                }
                true
            }
            None => false,
        }
    }

    pub fn on_rssi(&mut self, from: &NodeId, rssi: f64, now_ms: u64) {
        if let Some(t) = self.tracked(from, now_ms) {
            t.range.update_rssi(rssi, now_ms);
            t.radio_seen_ms = Some(now_ms);
        }
    }

    pub fn on_ranging(&mut self, from: &NodeId, distance_m: f64, source: Source, now_ms: u64) {
        let caps = self.caps;
        if let Some(t) = self.tracked(from, now_ms) {
            let supported = match source {
                Source::Uwb => caps.uwb,
                Source::ChannelSounding => caps.channel_sounding,
                Source::WifiRtt => caps.wifi_rtt,
                _ => true,
            };
            if supported {
                t.range.update_distance(distance_m, source, now_ms);
                t.precise_seen_ms = Some(now_ms);
            }
        }
    }

    /// Best guidance available now, picking the most precise fresh layer.
    pub fn guidance(
        &mut self,
        friend: &NodeId,
        me: Option<&GeoPoint>,
        heading: Option<f64>,
        now_ms: u64,
    ) -> Option<Guidance> {
        const FRESH_MS: u64 = 5_000;
        let t = self.tracked(friend, now_ms)?;
        let fresh = |s: Option<u64>| {
            s.map(|x| now_ms.saturating_sub(x) < FRESH_MS)
                .unwrap_or(false)
        };
        let geo_dir = match (me, t.latest.as_ref(), heading) {
            (Some(a), Some(b), Some(h)) => Some(relative_direction(bearing_deg(a, b), h)),
            _ => None,
        };
        if fresh(t.precise_seen_ms) || fresh(t.radio_seen_ms) {
            let e = t.range.estimate()?;
            let layer = if fresh(t.precise_seen_ms) {
                Layer::Precision
            } else {
                Layer::Nearby
            };
            return Some(Guidance {
                layer,
                distance_m: e.distance_m,
                sigma_m: e.sigma_m,
                direction: geo_dir,
                confidence: e.level,
            });
        }
        let (a, b) = (me?, t.latest?);
        let d = haversine_m(a, &b);
        let sigma = (a.accuracy_m.powi(2) + b.accuracy_m.powi(2)).sqrt();
        let confidence = if sigma < d * 0.2 {
            ConfidenceLevel::Medium
        } else {
            ConfidenceLevel::Low
        };
        Some(Guidance {
            layer: Layer::Geo,
            distance_m: d,
            sigma_m: sigma,
            direction: geo_dir,
            confidence,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(lat: f64, lon: f64, at: u64) -> GeoPoint {
        GeoPoint {
            lat,
            lon,
            accuracy_m: 5.0,
            at_ms: at,
        }
    }

    #[test]
    fn geo_maths() {
        // One degree of latitude is about 111.2 km.
        let d = haversine_m(&pt(0.0, 0.0, 0), &pt(1.0, 0.0, 0));
        assert!((d - 111_195.0).abs() < 50.0, "{d}");
        assert!((bearing_deg(&pt(0.0, 0.0, 0), &pt(1.0, 0.0, 0)) - 0.0).abs() < 1e-6);
        assert!((bearing_deg(&pt(0.0, 0.0, 0), &pt(0.0, 1.0, 0)) - 90.0).abs() < 1e-6);
        assert_eq!(relative_direction(30.0, 0.0), "ahead and slightly right");
        assert_eq!(relative_direction(350.0, 10.0), "ahead and slightly left");
        assert_eq!(relative_direction(180.0, 0.0), "behind you");
    }

    #[test]
    fn consent_expiry_and_revocation() {
        let alex = NodeId::from_index(1);
        let mut f = Finder::new(Capabilities::default());
        assert!(!f.may_share_with(&alex, 0), "nothing is shared by default");
        f.grant(alex, 0, 60_000);
        assert!(f.may_share_with(&alex, 59_999));
        assert!(!f.may_share_with(&alex, 60_000), "grants expire");
        f.grant(alex, 100_000, 60_000);
        f.revoke(&alex);
        assert!(!f.may_share_with(&alex, 100_001), "revocation is immediate");
    }

    #[test]
    fn layers_switch_from_geo_to_precision() {
        let sam = NodeId::from_index(2);
        let mut f = Finder::new(Capabilities {
            uwb: true,
            ..Default::default()
        });
        // Without a grant, updates are ignored.
        assert!(!f.on_location(&sam, pt(51.5, -0.12, 0), 0));
        f.accept_grant(
            ShareGrant {
                friend: NodeId::from_index(1),
                granted_ms: 0,
                expires_ms: 3_600_000,
                revoked: false,
            },
            sam,
        );
        assert!(f.on_location(&sam, pt(51.5009, -0.1200, 0), 0));
        let me = pt(51.5000, -0.1200, 0);
        let g = f.guidance(&sam, Some(&me), Some(0.0), 1_000).unwrap();
        assert_eq!(g.layer, Layer::Geo);
        assert!((g.distance_m - 100.0).abs() < 2.0);
        assert_eq!(g.direction, Some("ahead"));
        for i in 0..20 {
            f.on_ranging(&sam, 12.4, Source::Uwb, 2_000 + i * 100);
        }
        let g = f.guidance(&sam, Some(&me), Some(0.0), 4_000).unwrap();
        assert_eq!(g.layer, Layer::Precision);
        assert!((g.distance_m - 12.4).abs() < 0.2);
        // After the grant expires everything about the friend is gone.
        assert!(f.guidance(&sam, Some(&me), Some(0.0), 3_600_000).is_none());
        assert!(!f.on_location(&sam, pt(0.0, 0.0, 1), 3_600_001));
    }

    #[test]
    fn unsupported_ranging_is_ignored() {
        let sam = NodeId::from_index(2);
        let mut f = Finder::new(Capabilities::default());
        f.accept_grant(
            ShareGrant {
                friend: NodeId::from_index(1),
                granted_ms: 0,
                expires_ms: 10_000,
                revoked: false,
            },
            sam,
        );
        f.on_ranging(&sam, 3.0, Source::Uwb, 100);
        assert!(f.guidance(&sam, None, None, 200).is_none());
    }
}
