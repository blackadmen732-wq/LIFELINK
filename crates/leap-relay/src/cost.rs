//! # LEAP cost model
//!
//! For each message at each encounter, LEAP scores every possible forwarding
//! action `a` and takes the cheapest:
//!
//! ```text
//! J(a) = w_p · E[T_a]  +  λ · P_fail(a)  +  μ · E_a  +  ν · B_a
//! ```
//!
//! * `E[T_a]` expected seconds until the recipient has the message, weighted
//!   by the message's urgency `w_p` (text counts more than a video chunk).
//! * `P_fail(a)` probability the message is never delivered before it expires.
//! * `E_a` radio energy in joules, made more expensive when the battery is low.
//! * `B_a` megabytes put on the air, made more expensive when airtime is congested.
//!
//! All four terms are in "seconds of delay the user would trade for this",
//! which is how the weights make them comparable. **This is a proposed research
//! model, not a validated algorithm**: the delivery-time model below is a
//! deliberately simple approximation, and the default weights are starting
//! points to be tuned in the simulator and then on real phones.
//!
//! ## Delivery-time model
//!
//! A holder with delivery predictability `P` (PRoPHET, RFC 6693) and `c`
//! copies of budget is treated as a source of delivery opportunities at rate
//!
//! ```text
//! r(P, c) = (P + p0) · (1 + ln c) / T_enc          (0 when c = 0)
//! ```
//!
//! where `T_enc` is a characteristic encounter interval and `p0` keeps
//! unknown carriers from looking useless. The `ln` term says extra copies help
//! but with diminishing returns. Holders are treated as independent, so the
//! time to first delivery is exponential with the summed rate. Transferring
//! over this link takes `t_tx = (queue + size) / throughput` and fails with
//! probability `1 - exp(-t_tx / contact)` if the peer walks away first.
//!
//! The candidate actions are: hold (carry), several spray splits, hand the
//! copy over, and Express (one extra copy to a peer that is connected to the
//! recipient). Direct delivery and relay consent are hard rules, not costs.

use leap_core::{Mode, Priority};
use leap_sentinel::{copy_budget, CrowdLevel};

use crate::policy::{BufferPolicy, Decision, MsgView, PeerView, RoutingPolicy, Utility};

/// Weights of the cost function. Defaults are untuned starting points.
#[derive(Clone, Copy, Debug)]
pub struct CostWeights {
    /// Urgency multiplier on expected delay, indexed by [`Priority::index`].
    pub urgency: [f64; 5],
    /// λ: cost of non-delivery, in seconds of delay.
    pub failure_s: f64,
    /// μ: seconds of delay worth one joule at full battery.
    pub energy_s_per_j: f64,
    /// ν: seconds of delay worth one megabyte of airtime when idle.
    pub airtime_s_per_mb: f64,
    /// Characteristic time between useful encounters, seconds.
    pub encounter_interval_s: f64,
    /// Floor added to predictability.
    pub p0: f64,
}

impl Default for CostWeights {
    fn default() -> Self {
        CostWeights {
            urgency: [4.0, 2.0, 1.0, 0.5, 0.25],
            failure_s: 1_800.0,
            energy_s_per_j: 5.0,
            airtime_s_per_mb: 30.0,
            encounter_interval_s: 120.0,
            p0: 0.05,
        }
    }
}

/// The score of one candidate action, broken down for explanation and tests.
#[derive(Clone, Copy, Debug)]
pub struct ActionCost {
    pub decision: Decision,
    pub expected_delay_s: f64,
    pub p_fail: f64,
    pub energy_j: f64,
    pub megabytes: f64,
    pub total: f64,
}

/// LEAP router driven by the cost model.
#[derive(Clone, Copy, Debug, Default)]
pub struct LeapCost {
    pub w: CostWeights,
}

impl LeapCost {
    fn rate(&self, p: f64, copies: u32) -> f64 {
        if copies == 0 {
            return 0.0;
        }
        (p + self.w.p0) * (1.0 + (copies as f64).ln()) / self.w.encounter_interval_s
    }

    /// Score every candidate action. Exposed so the app and tests can show *why*.
    pub fn evaluate<K>(
        &self,
        msg: &MsgView<K>,
        peer: &PeerView<K>,
        util: &dyn Utility<K>,
    ) -> Vec<ActionCost> {
        let link = &peer.link;
        let ttl = (msg.ttl_left_ms as f64 / 1000.0).max(0.001);
        let urgency = self.w.urgency[msg.priority.index().min(4)];
        let mb = msg.size_bytes as f64 / 1_000_000.0;
        let energy_weight = self.w.energy_s_per_j / link.battery.clamp(0.05, 1.0);
        let airtime_weight =
            self.w.airtime_s_per_mb * (1.0 + 4.0 * link.congestion.clamp(0.0, 1.0));
        let p_me = util.mine(&msg.dst);
        let p_peer = util.peers(&msg.dst);

        let t_tx = (link.queue_bytes_ahead as f64 + msg.size_bytes as f64) * 8.0
            / link.throughput_bps.max(1.0);
        let p_link_fail = 1.0 - (-t_tx * 1000.0 / link.expected_contact_ms.max(1.0)).exp();

        let r_hold = self.rate(p_me, msg.copies);
        let delay = |r: f64| if r > 0.0 { (1.0 / r).min(ttl) } else { ttl };
        let fail = |r: f64, t: f64| (-(t.max(0.0)) * r).exp();

        let mut out = Vec::new();
        let mut push = |decision: Decision, d: f64, f: f64, sent: bool| {
            let (e, b) = if sent {
                (link.energy_j_per_mb * mb, mb)
            } else {
                (0.0, 0.0)
            };
            let total = urgency * d + self.w.failure_s * f + energy_weight * e + airtime_weight * b;
            out.push(ActionCost {
                decision,
                expected_delay_s: d,
                p_fail: f,
                energy_j: e,
                megabytes: b,
                total,
            });
        };

        // Hold: keep carrying every copy.
        push(Decision::Skip, delay(r_hold), fail(r_hold, ttl), false);

        // Any transfer: success with prob (1 - p_link_fail), otherwise nothing changed.
        let transfer = |r_after: f64| {
            let d = t_tx + (1.0 - p_link_fail) * delay(r_after) + p_link_fail * delay(r_hold);
            let f =
                (1.0 - p_link_fail) * fail(r_after, ttl - t_tx) + p_link_fail * fail(r_hold, ttl);
            (d, f)
        };

        // Express: the peer will deliver within the contact, one extra copy.
        if peer.connected_to_dst {
            let r_express = 1.0 / (2.0 * t_tx + 0.5);
            let (d, f) = transfer(r_hold + r_express);
            push(
                Decision::Replicate {
                    give: 1,
                    keep: msg.copies,
                    mode: Mode::Express,
                },
                d,
                f,
                true,
            );
        }

        // Pulse: split the budget.
        if msg.copies > 1 {
            let c = msg.copies;
            let mut gives = vec![1, c / 2, c - 1];
            let share = if p_me + p_peer < 1e-6 {
                0.5
            } else {
                p_peer / (p_me + p_peer)
            };
            gives.push(((c as f64 * share).round() as u32).clamp(1, c - 1));
            gives.sort_unstable();
            gives.dedup();
            for g in gives.into_iter().filter(|g| *g >= 1 && *g < c) {
                let (d, f) = transfer(self.rate(p_me, c - g) + self.rate(p_peer, g));
                push(
                    Decision::Replicate {
                        give: g,
                        keep: c - g,
                        mode: Mode::Pulse,
                    },
                    d,
                    f,
                    true,
                );
            }
        }

        // Handoff: move the whole budget to the peer.
        if msg.copies >= 1 {
            let (d, f) = transfer(self.rate(p_peer, msg.copies));
            push(Decision::Handoff, d, f, true);
        }
        out
    }
}

impl<K: PartialEq> RoutingPolicy<K> for LeapCost {
    fn name(&self) -> &'static str {
        "LEAP cost model J(a)"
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
        self.evaluate(msg, peer, util)
            .into_iter()
            .min_by(|a, b| a.total.total_cmp(&b.total))
            .map(|a| a.decision)
            .unwrap_or(Decision::Skip)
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
    use crate::policy::LinkEstimate;

    struct U(f64, f64);
    impl Utility<u32> for U {
        fn mine(&self, _: &u32) -> f64 {
            self.0
        }
        fn peers(&self, _: &u32) -> f64 {
            self.1
        }
    }
    fn msg(copies: u32, priority: Priority, size: u32) -> MsgView<u32> {
        MsgView {
            dst: 9,
            priority,
            copies,
            size_bytes: size,
            ttl_left_ms: 3_600_000,
        }
    }
    fn peer(link: LinkEstimate) -> PeerView<u32> {
        PeerView {
            id: 2,
            may_relay: true,
            connected_to_dst: false,
            link,
        }
    }
    fn d(m: &MsgView<u32>, p: &PeerView<u32>, u: &U) -> Decision {
        RoutingPolicy::<u32>::decide(&LeapCost::default(), m, p, u)
    }

    #[test]
    fn hard_rules_first() {
        let p = PeerView {
            id: 9,
            may_relay: false,
            ..peer(LinkEstimate::default())
        };
        assert_eq!(
            d(&msg(4, Priority::High, 500), &p, &U(0.0, 0.0)),
            Decision::Deliver
        );
        let p = PeerView {
            may_relay: false,
            ..peer(LinkEstimate::default())
        };
        assert_eq!(
            d(&msg(4, Priority::High, 500), &p, &U(0.0, 1.0)),
            Decision::Skip
        );
    }

    #[test]
    fn text_with_budget_is_sprayed() {
        assert!(matches!(
            d(
                &msg(8, Priority::High, 600),
                &peer(LinkEstimate::default()),
                &U(0.2, 0.2)
            ),
            Decision::Replicate {
                mode: Mode::Pulse,
                ..
            }
        ));
    }

    #[test]
    fn better_carrier_gets_the_last_copy_worse_one_does_not() {
        let l = LinkEstimate::default();
        assert_eq!(
            d(&msg(1, Priority::High, 600), &peer(l), &U(0.1, 0.8)),
            Decision::Handoff
        );
        assert_eq!(
            d(&msg(1, Priority::High, 600), &peer(l), &U(0.8, 0.1)),
            Decision::Skip
        );
    }

    #[test]
    fn express_when_peer_sees_recipient() {
        let p = PeerView {
            connected_to_dst: true,
            ..peer(LinkEstimate::default())
        };
        assert_eq!(
            d(&msg(1, Priority::High, 600), &p, &U(0.0, 0.0)).mode(),
            Mode::Express
        );
    }

    #[test]
    fn congestion_and_low_battery_hold_back_bulk_but_not_text() {
        let busy = LinkEstimate {
            congestion: 1.0,
            battery: 0.1,
            throughput_bps: 250_000.0,
            ..LinkEstimate::default()
        };
        // A 4 MB video piece to a marginally better carrier: not worth the airtime and battery.
        assert_eq!(
            d(
                &msg(1, Priority::Bulk, 4_000_000),
                &peer(busy),
                &U(0.30, 0.35)
            ),
            Decision::Skip
        );
        // The same situation for a short text: still moves.
        assert_eq!(
            d(&msg(1, Priority::High, 600), &peer(busy), &U(0.30, 0.5)),
            Decision::Handoff
        );
    }

    #[test]
    fn short_contact_discourages_big_transfers() {
        let brief = LinkEstimate {
            expected_contact_ms: 500.0,
            ..LinkEstimate::default()
        };
        // 1 MB over BLE takes ~32 s; a contact of half a second will almost surely break it.
        assert_eq!(
            d(
                &msg(1, Priority::Background, 1_000_000),
                &peer(brief),
                &U(0.1, 0.9)
            ),
            Decision::Skip
        );
    }

    #[test]
    fn costs_are_explained() {
        let c = LeapCost::default().evaluate(
            &msg(8, Priority::High, 600),
            &peer(LinkEstimate::default()),
            &U(0.2, 0.4),
        );
        assert!(c.len() >= 4);
        assert!(c
            .iter()
            .all(|a| a.total.is_finite() && (0.0..=1.0).contains(&a.p_fail)));
    }
}
