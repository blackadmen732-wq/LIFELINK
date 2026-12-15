//! Delivery predictability, as defined by PRoPHET (RFC 6693, section 2.1.2).
//!
//! `P(a,b)` estimates how likely node `a` is to meet `b` again soon:
//!
//! * on meeting b: `P = P + (1 - P) * P_init`
//! * over time:    `P = P * gamma^k` for k elapsed aging units
//! * transitively: `P(a,c) = max(P(a,c), P(a,b) * P(b,c) * beta)`
//!
//! Tables are capped at `max_entries` (lowest values dropped) so memory and
//! per-encounter work stay bounded in a 50,000-person crowd.

use std::collections::HashMap;
use std::hash::Hash;

#[derive(Clone, Copy, Debug)]
pub struct ProphetParams {
    pub p_init: f64,
    pub beta: f64,
    pub gamma: f64,
    pub aging_unit_ms: u64,
    pub max_entries: usize,
    /// Only this many of the peer's strongest entries are used transitively.
    pub transitive_top: usize,
}

impl Default for ProphetParams {
    fn default() -> Self {
        // RFC 6693 suggests P_encounter_max 0.7, beta 0.9 and gamma 0.999 per
        // second-ish unit; the original paper used 0.75 / 0.25 / 0.98. We use the
        // paper's values with a 30 s aging unit, which suits crowd timescales.
        ProphetParams {
            p_init: 0.75,
            beta: 0.25,
            gamma: 0.98,
            aging_unit_ms: 30_000,
            max_entries: 64,
            transitive_top: 16,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Predictability<K: Copy + Eq + Hash + Ord> {
    params: ProphetParams,
    table: HashMap<K, f64>,
    last_aged_ms: u64,
}

impl<K: Copy + Eq + Hash + Ord> Predictability<K> {
    pub fn new(params: ProphetParams) -> Self {
        Predictability {
            params,
            table: HashMap::new(),
            last_aged_ms: 0,
        }
    }

    pub fn get(&self, dst: &K) -> f64 {
        self.table.get(dst).copied().unwrap_or(0.0)
    }

    pub fn len(&self) -> usize {
        self.table.len()
    }
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    pub fn age(&mut self, now_ms: u64) {
        let units = now_ms.saturating_sub(self.last_aged_ms) / self.params.aging_unit_ms.max(1);
        if units == 0 {
            return;
        }
        let factor = self.params.gamma.powi(units.min(10_000) as i32);
        self.table.retain(|_, p| {
            *p *= factor;
            *p > 1e-4
        });
        self.last_aged_ms += units * self.params.aging_unit_ms;
    }

    /// Direct encounter with `peer`.
    pub fn on_encounter(&mut self, peer: K, now_ms: u64) {
        self.age(now_ms);
        let p = self.table.entry(peer).or_insert(0.0);
        *p += (1.0 - *p) * self.params.p_init;
        self.prune(Some(peer));
    }

    /// Transitive update using the peer's strongest entries.
    pub fn transitive(&mut self, peer: K, peer_entries: &[(K, f64)], me: K) {
        let p_ab = self.get(&peer);
        for (c, p_bc) in peer_entries.iter().take(self.params.transitive_top) {
            if *c == me || *c == peer {
                continue;
            }
            let candidate = p_ab * p_bc * self.params.beta;
            let e = self.table.entry(*c).or_insert(0.0);
            if candidate > *e {
                *e = candidate;
            }
        }
        self.prune(Some(peer));
    }

    /// Strongest entries first: this is what a node advertises to peers.
    pub fn top(&self, n: usize) -> Vec<(K, f64)> {
        let mut v: Vec<(K, f64)> = self.table.iter().map(|(k, p)| (*k, *p)).collect();
        // Ties broken by id so every phone (and every simulator run) agrees.
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }

    /// Keep the strongest `max_entries`. The peer just met is never evicted:
    /// with many equal values, an unstable tie-break could otherwise drop the
    /// one contact we are certain about.
    fn prune(&mut self, protect: Option<K>) {
        if self.table.len() <= self.params.max_entries {
            return;
        }
        let protected = protect.and_then(|k| self.table.get(&k).map(|p| (k, *p)));
        let mut keep = self.top(self.params.max_entries);
        if let Some((k, p)) = protected {
            if !keep.iter().any(|(x, _)| *x == k) {
                keep.pop();
                keep.push((k, p));
            }
        }
        self.table = keep.into_iter().collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encounter_age_transitive() {
        let mut p = Predictability::<u32>::new(ProphetParams::default());
        p.on_encounter(2, 0);
        assert!((p.get(&2) - 0.75).abs() < 1e-9);
        p.on_encounter(2, 0);
        assert!((p.get(&2) - 0.9375).abs() < 1e-9);
        p.age(30_000 * 10);
        assert!(p.get(&2) < 0.9375 * 0.99);
        p.transitive(2, &[(3, 0.8)], 1);
        let expected = p.get(&2) * 0.8 * 0.25;
        assert!((p.get(&3) - expected).abs() < 1e-9);
        assert_eq!(p.get(&99), 0.0);
    }

    #[test]
    fn bounded_table() {
        let params = ProphetParams {
            max_entries: 8,
            ..Default::default()
        };
        let mut p = Predictability::<u32>::new(params);
        for i in 0..100 {
            p.on_encounter(i, i as u64 * 1000);
        }
        assert_eq!(p.len(), 8);
        assert!(p.get(&99) > 0.0, "most recent contacts survive pruning");
    }
}
