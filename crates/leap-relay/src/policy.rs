use leap_core::{Mode, Priority};
use leap_sentinel::{copy_budget, CrowdLevel};

/// What a router needs to know about a buffered message.
#[derive(Clone, Copy, Debug)]
pub struct MsgView<K> {
    pub dst: K,
    pub priority: Priority,
    /// Copy budget currently held by this node for this message.
    pub copies: u32,
    /// Encoded packet size.
    pub size_bytes: u32,
    /// Time left before the message expires.
    pub ttl_left_ms: u64,
}

/// What this node knows about the neighbour it is talking to.
#[derive(Clone, Copy, Debug)]
pub struct PeerView<K> {
    pub id: K,
    /// The neighbour's SENTINEL says it accepts relay traffic.
    pub may_relay: bool,
    /// The neighbour advertised (in its beacon summary) a live link to the destination.
    pub connected_to_dst: bool,
    /// What VELOCITY and SENTINEL currently estimate about this link.
    pub link: LinkEstimate,
}

/// Link and resource estimates used by the cost model ([`crate::cost`]).
/// The heuristic policies ignore it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkEstimate {
    /// Usable throughput of the chosen link, bits per second.
    pub throughput_bps: f64,
    /// How long the peer is expected to stay reachable.
    pub expected_contact_ms: f64,
    /// Bytes already queued ahead of this message on the link.
    pub queue_bytes_ahead: u64,
    /// Radio energy per transmitted megabyte, joules.
    pub energy_j_per_mb: f64,
    /// This phone's battery level, 0..1.
    pub battery: f64,
    /// Local airtime congestion, 0 (idle) .. 1 (saturated); from SENTINEL's crowd level.
    pub congestion: f64,
}

impl Default for LinkEstimate {
    /// Conservative Bluetooth LE assumptions. Not measured on hardware.
    fn default() -> Self {
        LinkEstimate {
            throughput_bps: 250_000.0,
            expected_contact_ms: 30_000.0,
            queue_bytes_ahead: 0,
            energy_j_per_mb: 2.0,
            battery: 1.0,
            congestion: 0.0,
        }
    }
}

/// Delivery-predictability lookups for the current encounter.
pub trait Utility<K> {
    fn mine(&self, dst: &K) -> f64;
    fn peers(&self, dst: &K) -> f64;
}

/// The outcome for one message at one encounter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Do not send now; keep carrying.
    Skip,
    /// Peer is the recipient. Send; the holder may then drop its copy.
    Deliver,
    /// Give the peer a copy carrying `give` copies of budget; keep `keep`.
    Replicate { give: u32, keep: u32, mode: Mode },
    /// Move the single copy to the peer (focus phase).
    Handoff,
}

impl Decision {
    pub fn mode(&self) -> Mode {
        match self {
            Decision::Deliver => Mode::Direct,
            Decision::Replicate { mode, .. } => *mode,
            Decision::Handoff | Decision::Skip => Mode::Carry,
        }
    }
}

/// How a full buffer chooses what to drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferPolicy {
    /// Drop the oldest message (the usual baseline in DTN studies).
    DropOldest,
    /// LEAP: drop bulk before interactive, and among equals the message with the
    /// most copies already spread (it is the most likely to survive elsewhere).
    LeapUtility,
}

pub trait RoutingPolicy<K>: Send + Sync {
    fn name(&self) -> &'static str;
    /// Copy budget for a message created now, given how many neighbours we see.
    fn initial_copies(&self, priority: Priority, neighbors: usize) -> u32;
    fn decide(&self, msg: &MsgView<K>, peer: &PeerView<K>, util: &dyn Utility<K>) -> Decision;
    /// Spread verifiable acks (anti-packets) and purge acknowledged copies.
    fn uses_acks(&self) -> bool {
        false
    }
    /// Send in priority order rather than arrival order.
    fn priority_scheduling(&self) -> bool {
        false
    }
    fn buffer_policy(&self) -> BufferPolicy {
        BufferPolicy::DropOldest
    }
    /// Uses PRoPHET tables (affects control-overhead accounting in the simulator).
    fn uses_predictability(&self) -> bool {
        false
    }
}

/// Flooding: every neighbour gets a copy of everything it lacks.
pub struct Epidemic;

impl<K: PartialEq> RoutingPolicy<K> for Epidemic {
    fn name(&self) -> &'static str {
        "Flooding (epidemic)"
    }
    fn initial_copies(&self, _: Priority, _: usize) -> u32 {
        u32::MAX
    }
    fn decide(&self, msg: &MsgView<K>, peer: &PeerView<K>, _: &dyn Utility<K>) -> Decision {
        if peer.id == msg.dst {
            Decision::Deliver
        } else {
            Decision::Replicate {
                give: u32::MAX,
                keep: u32::MAX,
                mode: Mode::Pulse,
            }
        }
    }
}

/// Binary Spray and Wait with a fixed budget L.
pub struct SprayAndWait {
    pub copies: u32,
}

impl<K: PartialEq> RoutingPolicy<K> for SprayAndWait {
    fn name(&self) -> &'static str {
        "Spray and Wait"
    }
    fn initial_copies(&self, _: Priority, _: usize) -> u32 {
        self.copies
    }
    fn decide(&self, msg: &MsgView<K>, peer: &PeerView<K>, _: &dyn Utility<K>) -> Decision {
        if peer.id == msg.dst {
            Decision::Deliver
        } else if msg.copies > 1 {
            let give = msg.copies / 2;
            Decision::Replicate {
                give,
                keep: msg.copies - give,
                mode: Mode::Pulse,
            }
        } else {
            Decision::Skip
        }
    }
}

/// PRoPHET with the GRTR forwarding strategy (copy when the peer is a better carrier).
pub struct Prophet;

impl<K: PartialEq> RoutingPolicy<K> for Prophet {
    fn name(&self) -> &'static str {
        "PRoPHET (encounter-based)"
    }
    fn initial_copies(&self, _: Priority, _: usize) -> u32 {
        u32::MAX
    }
    fn decide(&self, msg: &MsgView<K>, peer: &PeerView<K>, util: &dyn Utility<K>) -> Decision {
        if peer.id == msg.dst {
            Decision::Deliver
        } else if util.peers(&msg.dst) > util.mine(&msg.dst) {
            Decision::Replicate {
                give: u32::MAX,
                keep: u32::MAX,
                mode: Mode::Pulse,
            }
        } else {
            Decision::Skip
        }
    }
    fn uses_predictability(&self) -> bool {
        true
    }
}

/// The LEAP adaptive router.
///
/// For each buffered message at an encounter, in order:
///
/// 1. **Direct**: the peer is the recipient, deliver.
/// 2. Respect consent: if the peer's SENTINEL declines relay traffic, skip.
/// 3. **Express**: the peer has a live link to the recipient, hand it one copy
///    now (it will deliver within the same contact). Bounded: one extra copy,
///    only when the recipient is one hop beyond the peer.
/// 4. **Pulse**: while more than one copy remains, split the budget in
///    proportion to delivery predictability (clamped to 25-75 %), instead of
///    Spray and Wait's blind halving.
/// 5. **Carry** with focus: with the last copy, keep carrying unless the peer
///    is clearly a better carrier (predictability higher by `focus_margin`),
///    in which case move the copy to it.
///
/// The initial budget comes from SENTINEL's Crowd Mode, so dense crowds spray
/// fewer copies. Acks purge copies network-wide and the scheduler sends
/// Control > High > Normal > Background > Bulk.
pub struct LeapAdaptive {
    pub focus_margin: f64,
    pub min_share: f64,
    pub max_share: f64,
}

impl Default for LeapAdaptive {
    fn default() -> Self {
        LeapAdaptive {
            focus_margin: 0.1,
            min_share: 0.25,
            max_share: 0.75,
        }
    }
}

impl<K: PartialEq> RoutingPolicy<K> for LeapAdaptive {
    fn name(&self) -> &'static str {
        "LEAP adaptive"
    }
    fn initial_copies(&self, priority: Priority, neighbors: usize) -> u32 {
        copy_budget(CrowdLevel::from_neighbors(neighbors), priority)
    }
    fn decide(&self, msg: &MsgView<K>, peer: &PeerView<K>, util: &dyn Utility<K>) -> Decision {
        if peer.id == msg.dst {
            return Decision::Deliver;
        }
        if !peer.may_relay {
            return Decision::Skip;
        }
        if peer.connected_to_dst {
            return Decision::Replicate {
                give: 1,
                keep: msg.copies,
                mode: Mode::Express,
            };
        }
        let mine = util.mine(&msg.dst);
        let theirs = util.peers(&msg.dst);
        if msg.copies > 1 {
            let share = if mine + theirs < 1e-6 {
                0.5
            } else {
                (theirs / (mine + theirs)).clamp(self.min_share, self.max_share)
            };
            let give = ((msg.copies as f64 * share).round() as u32).clamp(1, msg.copies - 1);
            return Decision::Replicate {
                give,
                keep: msg.copies - give,
                mode: Mode::Pulse,
            };
        }
        if theirs > mine + self.focus_margin {
            Decision::Handoff
        } else {
            Decision::Skip
        }
    }
    fn uses_acks(&self) -> bool {
        true
    }
    fn priority_scheduling(&self) -> bool {
        true
    }
    fn buffer_policy(&self) -> BufferPolicy {
        BufferPolicy::LeapUtility
    }
    fn uses_predictability(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct U(f64, f64);
    impl Utility<u32> for U {
        fn mine(&self, _: &u32) -> f64 {
            self.0
        }
        fn peers(&self, _: &u32) -> f64 {
            self.1
        }
    }

    fn msg(copies: u32) -> MsgView<u32> {
        MsgView {
            dst: 9,
            priority: Priority::High,
            copies,
            size_bytes: 1024,
            ttl_left_ms: 3_600_000,
        }
    }
    fn peer(id: u32) -> PeerView<u32> {
        PeerView {
            id,
            may_relay: true,
            connected_to_dst: false,
            link: LinkEstimate::default(),
        }
    }

    #[test]
    fn direct_always_wins() {
        let leap = LeapAdaptive::default();
        let p = PeerView {
            may_relay: false,
            ..peer(9)
        };
        assert_eq!(leap.decide(&msg(1), &p, &U(0.0, 0.0)), Decision::Deliver);
    }

    #[test]
    fn consent_is_respected() {
        let leap = LeapAdaptive::default();
        let p = PeerView {
            may_relay: false,
            ..peer(2)
        };
        assert_eq!(leap.decide(&msg(8), &p, &U(0.0, 1.0)), Decision::Skip);
    }

    #[test]
    fn express_when_peer_sees_recipient() {
        let leap = LeapAdaptive::default();
        let p = PeerView {
            connected_to_dst: true,
            ..peer(2)
        };
        let d = leap.decide(&msg(1), &p, &U(0.0, 0.0));
        assert_eq!(d.mode(), Mode::Express);
        assert_eq!(
            d,
            Decision::Replicate {
                give: 1,
                keep: 1,
                mode: Mode::Express
            }
        );
    }

    #[test]
    fn weighted_pulse_spray() {
        let leap = LeapAdaptive::default();
        // Unknown utilities: even split like binary spray.
        assert_eq!(
            leap.decide(&msg(8), &peer(2), &U(0.0, 0.0)),
            Decision::Replicate {
                give: 4,
                keep: 4,
                mode: Mode::Pulse
            }
        );
        // Peer is a much better carrier: it gets 75 %.
        assert_eq!(
            leap.decide(&msg(8), &peer(2), &U(0.1, 0.9)),
            Decision::Replicate {
                give: 6,
                keep: 2,
                mode: Mode::Pulse
            }
        );
        // Peer is worse: it still gets at least 25 % so copies keep spreading.
        assert_eq!(
            leap.decide(&msg(8), &peer(2), &U(0.9, 0.0)),
            Decision::Replicate {
                give: 2,
                keep: 6,
                mode: Mode::Pulse
            }
        );
        // Never gives away the last copy in Pulse.
        assert_eq!(
            leap.decide(&msg(2), &peer(2), &U(0.0, 1.0)),
            Decision::Replicate {
                give: 1,
                keep: 1,
                mode: Mode::Pulse
            }
        );
    }

    #[test]
    fn focus_phase() {
        let leap = LeapAdaptive::default();
        assert_eq!(
            leap.decide(&msg(1), &peer(2), &U(0.3, 0.35)),
            Decision::Skip,
            "not clearly better: carry"
        );
        assert_eq!(
            leap.decide(&msg(1), &peer(2), &U(0.3, 0.6)),
            Decision::Handoff
        );
    }

    #[test]
    fn baselines() {
        let sw = SprayAndWait { copies: 8 };
        assert_eq!(
            RoutingPolicy::<u32>::decide(&sw, &msg(1), &peer(2), &U(0.0, 1.0)),
            Decision::Skip
        );
        assert_eq!(
            RoutingPolicy::<u32>::decide(&sw, &msg(5), &peer(2), &U(0.0, 0.0)),
            Decision::Replicate {
                give: 2,
                keep: 3,
                mode: Mode::Pulse
            }
        );
        assert!(matches!(
            RoutingPolicy::<u32>::decide(&Epidemic, &msg(1), &peer(2), &U(0.0, 0.0)),
            Decision::Replicate { .. }
        ));
        assert_eq!(
            RoutingPolicy::<u32>::decide(&Prophet, &msg(1), &peer(2), &U(0.5, 0.4)),
            Decision::Skip
        );
    }

    #[test]
    fn crowd_aware_budget() {
        let leap = LeapAdaptive::default();
        let sparse = RoutingPolicy::<u32>::initial_copies(&leap, Priority::High, 1);
        let dense = RoutingPolicy::<u32>::initial_copies(&leap, Priority::High, 80);
        assert!(sparse > dense);
    }
}
