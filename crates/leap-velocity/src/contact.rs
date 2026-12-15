//! Contact prediction: how long will this neighbour stay reachable, and how
//! many bytes can safely cross before it walks away?
//!
//! ```text
//! B_safe = η · R · max(0, T − S)
//! ```
//!
//! `R` usable throughput (bytes/s), `T` predicted remaining contact time,
//! `S` time reserved for setup and acknowledgement, `η` a safety factor.
//! With the defaults (η = 0.7, S = 300 ms), a 5 Mbps link with 3 s left gives
//! 1.18 MB. Anything bigger is sent in chunks that each fit, so a broken
//! contact costs at most one chunk instead of a whole transfer.
//!
//! `T` is predicted from two lightweight signals, no learned model:
//! 1. the typical length of past contacts with this kind of neighbour
//!    (an exponentially weighted mean), minus how long this one has lasted, and
//! 2. the signal-strength trend: a falling RSSI (people moving apart) shortens
//!    the estimate in proportion to how fast it falls.
//!
//! These are deliberately simple so they run per neighbour on every scan.
//! Whether they predict real contacts well is an open question for field tests.

/// Defaults from the LIFELINK design notes (targets, not measurements).
pub const SAFETY_FACTOR: f64 = 0.7;
pub const RESERVED_MS: f64 = 300.0;

/// Bytes that can safely be sent in the time left.
pub fn safe_budget_bytes(
    throughput_bps: f64,
    remaining_ms: f64,
    reserved_ms: f64,
    safety: f64,
) -> u64 {
    let bytes_per_s = throughput_bps / 8.0;
    (safety * bytes_per_s * ((remaining_ms - reserved_ms).max(0.0) / 1000.0)).floor() as u64
}

/// Per-neighbour contact tracker.
#[derive(Clone, Debug)]
pub struct ContactPredictor {
    /// EWMA of completed contact durations, ms (shared across neighbours of a kind).
    pub typical_ms: f64,
    alpha: f64,
    started_ms: Option<u64>,
    /// (time, rssi) samples of the current contact, newest last, at most 8.
    samples: Vec<(u64, f64)>,
    /// RSSI at which the link is considered lost.
    pub floor_dbm: f64,
}

impl Default for ContactPredictor {
    fn default() -> Self {
        ContactPredictor {
            typical_ms: 20_000.0,
            alpha: 0.2,
            started_ms: None,
            samples: Vec::new(),
            floor_dbm: -95.0,
        }
    }
}

impl ContactPredictor {
    pub fn on_seen(&mut self, now_ms: u64, rssi_dbm: f64) {
        if self.started_ms.is_none() {
            self.started_ms = Some(now_ms);
        }
        self.samples.push((now_ms, rssi_dbm));
        if self.samples.len() > 8 {
            self.samples.remove(0);
        }
    }

    /// The contact ended: learn its length.
    pub fn on_lost(&mut self, now_ms: u64) {
        if let Some(s) = self.started_ms.take() {
            let d = now_ms.saturating_sub(s) as f64;
            self.typical_ms = (1.0 - self.alpha) * self.typical_ms + self.alpha * d;
        }
        self.samples.clear();
    }

    /// RSSI slope in dB per second (least squares over recent samples).
    pub fn rssi_slope(&self) -> f64 {
        let n = self.samples.len();
        if n < 3 {
            return 0.0;
        }
        let t0 = self.samples[0].0 as f64;
        let xs: Vec<f64> = self
            .samples
            .iter()
            .map(|(t, _)| (*t as f64 - t0) / 1000.0)
            .collect();
        let ys: Vec<f64> = self.samples.iter().map(|(_, r)| *r).collect();
        let mx = xs.iter().sum::<f64>() / n as f64;
        let my = ys.iter().sum::<f64>() / n as f64;
        let sxx: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum();
        if sxx < 1e-9 {
            return 0.0;
        }
        xs.iter()
            .zip(&ys)
            .map(|(x, y)| (x - mx) * (y - my))
            .sum::<f64>()
            / sxx
    }

    /// Predicted remaining contact time, ms.
    pub fn remaining_ms(&self, now_ms: u64) -> f64 {
        let Some(start) = self.started_ms else {
            return 0.0;
        };
        let elapsed = now_ms.saturating_sub(start) as f64;
        // Memoryless floor: a contact that already outlived the typical one
        // is still expected to last a fraction of it.
        let history = (self.typical_ms - elapsed).max(self.typical_ms * 0.25);
        let slope = self.rssi_slope();
        let last = self.samples.last().map(|s| s.1).unwrap_or(self.floor_dbm);
        if slope < -0.5 {
            // Falling signal: time until it reaches the floor at the current rate.
            let trend_ms = ((last - self.floor_dbm).max(0.0) / -slope) * 1000.0;
            history.min(trend_ms)
        } else {
            history
        }
    }

    pub fn safe_budget(&self, now_ms: u64, throughput_bps: f64) -> u64 {
        safe_budget_bytes(
            throughput_bps,
            self.remaining_ms(now_ms),
            RESERVED_MS,
            SAFETY_FACTOR,
        )
    }
}

/// Deadline-aware score for choosing between neighbours for one transfer.
/// Higher is better; 0 means "this neighbour cannot finish it in time".
///
/// The expected completion time is the transfer time if it fits in the safe
/// budget, otherwise it is not completed in this contact. Urgent data cares
/// more about speed; messages near their deadline score higher so they are
/// not starved behind fresher ones.
pub fn deadline_score(
    bytes: u64,
    budget_bytes: u64,
    throughput_bps: f64,
    time_to_deadline_ms: f64,
    urgency: f64,
) -> f64 {
    if bytes > budget_bytes || throughput_bps <= 0.0 {
        return 0.0;
    }
    let t_ms = bytes as f64 * 8.0 / throughput_bps * 1000.0;
    if t_ms >= time_to_deadline_ms {
        return 0.0;
    }
    let slack = (time_to_deadline_ms - t_ms) / time_to_deadline_ms.max(1.0);
    urgency / (1.0 + t_ms / 1000.0) * (2.0 - slack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_design_example() {
        // 5 Mbps, 3 s left, eta 0.7, 300 ms reserved -> 1,181,250 bytes.
        assert_eq!(
            safe_budget_bytes(5_000_000.0, 3_000.0, 300.0, 0.7),
            1_181_250
        );
        assert_eq!(safe_budget_bytes(5_000_000.0, 200.0, 300.0, 0.7), 0);
    }

    #[test]
    fn walking_away_shortens_prediction() {
        let mut steady = ContactPredictor::default();
        let mut leaving = ContactPredictor::default();
        for i in 0..6u64 {
            steady.on_seen(i * 1000, -60.0);
            leaving.on_seen(i * 1000, -60.0 - 6.0 * i as f64); // -6 dB/s
        }
        let now = 5_000;
        assert!(leaving.rssi_slope() < -5.0);
        assert!(leaving.remaining_ms(now) < steady.remaining_ms(now));
        // -90 dBm now, floor -95, falling 6 dB/s: under a second left.
        assert!(leaving.remaining_ms(now) < 1_000.0);
        assert!(leaving.safe_budget(now, 2_000_000.0) < steady.safe_budget(now, 2_000_000.0));
    }

    #[test]
    fn learns_typical_contact_length() {
        let mut p = ContactPredictor::default();
        for k in 0..20u64 {
            let s = k * 100_000;
            p.on_seen(s, -70.0);
            p.on_lost(s + 5_000);
        }
        assert!((p.typical_ms - 5_000.0).abs() < 600.0);
    }

    #[test]
    fn deadline_score_prefers_feasible_fast_links() {
        let fast = deadline_score(400_000, 1_000_000, 5_000_000.0, 60_000.0, 1.0);
        let slow = deadline_score(400_000, 1_000_000, 250_000.0, 60_000.0, 1.0);
        let too_big = deadline_score(400_000, 100_000, 5_000_000.0, 60_000.0, 1.0);
        let too_late = deadline_score(400_000, 1_000_000, 250_000.0, 1_000.0, 1.0);
        assert!(fast > slow && slow > 0.0);
        assert_eq!(too_big, 0.0);
        assert_eq!(too_late, 0.0);
    }
}
