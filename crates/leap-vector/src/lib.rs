//! # VECTOR
//!
//! The maths under FIND: turn noisy radio measurements into a stable distance
//! (and direction) estimate with an honest uncertainty.
//!
//! * [`PathLossModel`]: Bluetooth RSSI to distance with the log-distance model
//!   `RSSI = P_1m - 10 n log10(d)`. RSSI is very noisy in crowds (bodies absorb
//!   2.4 GHz), so the model also converts a dB noise level into a distance
//!   variance that grows with distance.
//! * [`RangeFilter`]: a constant-velocity **Kalman filter** over
//!   `[distance, closing speed]` that fuses measurements of any kind
//!   (RSSI, Bluetooth Channel Sounding, UWB, Wi-Fi RTT, GPS) weighted by their
//!   variance, and rejects outliers with a chi-square innovation gate.
//! * [`BearingFilter`]: smooths direction readings (UWB angle-of-arrival or
//!   GPS bearing) on the circle, so 359 deg and 1 deg average to 0 deg, not 180 deg.
//!
//! The noise figures below are starting assumptions; calibration on real
//! phones is phase 2 work.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Rssi,
    ChannelSounding,
    Uwb,
    WifiRtt,
    Gps,
}

impl Source {
    /// Assumed 1-sigma measurement error in metres (RSSI is handled separately).
    pub fn sigma_m(self) -> f64 {
        match self {
            Source::Uwb => 0.1,
            Source::ChannelSounding => 0.5,
            Source::WifiRtt => 1.5,
            Source::Gps => 6.0,
            Source::Rssi => f64::NAN,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PathLossModel {
    /// Expected RSSI at 1 m, dBm.
    pub rssi_at_1m: f64,
    /// Path-loss exponent: about 2 in open air, 2.5 to 3.5 in a crowd.
    pub exponent: f64,
    /// RSSI noise, 1-sigma, in dB.
    pub sigma_db: f64,
}

impl Default for PathLossModel {
    fn default() -> Self {
        PathLossModel {
            rssi_at_1m: -59.0,
            exponent: 2.5,
            sigma_db: 6.0,
        }
    }
}

impl PathLossModel {
    pub fn distance(&self, rssi: f64) -> f64 {
        10f64
            .powf((self.rssi_at_1m - rssi) / (10.0 * self.exponent))
            .clamp(0.1, 500.0)
    }
    pub fn rssi(&self, distance: f64) -> f64 {
        self.rssi_at_1m - 10.0 * self.exponent * distance.max(0.1).log10()
    }
    /// Distance variance implied by `sigma_db` at distance `d` (first-order propagation).
    pub fn variance_at(&self, d: f64) -> f64 {
        let k = std::f64::consts::LN_10 / (10.0 * self.exponent);
        (d * k * self.sigma_db).powi(2)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfidenceLevel {
    High,
    Medium,
    Low,
}

#[derive(Clone, Copy, Debug)]
pub struct Estimate {
    pub distance_m: f64,
    pub closing_speed_mps: f64,
    pub sigma_m: f64,
    pub level: ConfidenceLevel,
}

/// Constant-velocity Kalman filter over distance.
#[derive(Clone, Debug)]
pub struct RangeFilter {
    x: [f64; 2],
    p: [[f64; 2]; 2],
    /// Process noise: how fast relative motion can change (m/s^2 spectral density).
    accel_noise: f64,
    initialised: bool,
    last_ms: u64,
    pub rssi_model: PathLossModel,
    pub rejected: u32,
}

impl RangeFilter {
    pub fn new(rssi_model: PathLossModel) -> Self {
        RangeFilter {
            x: [0.0, 0.0],
            p: [[1e6, 0.0], [0.0, 1e2]],
            accel_noise: 0.5,
            initialised: false,
            last_ms: 0,
            rssi_model,
            rejected: 0,
        }
    }

    fn predict(&mut self, now_ms: u64) {
        let dt = (now_ms.saturating_sub(self.last_ms) as f64 / 1000.0).min(30.0);
        self.last_ms = now_ms;
        if dt <= 0.0 {
            return;
        }
        // x = F x, P = F P F' + Q with F = [[1, dt], [0, 1]].
        self.x[0] += dt * self.x[1];
        let p = self.p;
        let p00 = p[0][0] + dt * (p[1][0] + p[0][1]) + dt * dt * p[1][1];
        let p01 = p[0][1] + dt * p[1][1];
        let p10 = p[1][0] + dt * p[1][1];
        let p11 = p[1][1];
        let q = self.accel_noise;
        self.p = [
            [p00 + q * dt.powi(4) / 4.0, p01 + q * dt.powi(3) / 2.0],
            [p10 + q * dt.powi(3) / 2.0, p11 + q * dt * dt],
        ];
        // Distance cannot be negative.
        if self.x[0] < 0.0 {
            self.x[0] = 0.0;
        }
    }

    /// Feed a direct distance measurement from `source`.
    /// Returns `false` if it was rejected as an outlier.
    pub fn update_distance(&mut self, measured_m: f64, source: Source, now_ms: u64) -> bool {
        let var = source.sigma_m().powi(2);
        self.update(measured_m, var, now_ms)
    }

    /// Feed a Bluetooth RSSI reading.
    pub fn update_rssi(&mut self, rssi_dbm: f64, now_ms: u64) -> bool {
        let d = self.rssi_model.distance(rssi_dbm);
        let var = self.rssi_model.variance_at(if self.initialised {
            self.x[0].max(0.5)
        } else {
            d
        });
        self.update(d, var, now_ms)
    }

    fn update(&mut self, z: f64, r: f64, now_ms: u64) -> bool {
        if !self.initialised {
            self.x = [z, 0.0];
            self.p = [[r, 0.0], [0.0, 4.0]];
            self.initialised = true;
            self.last_ms = now_ms;
            return true;
        }
        self.predict(now_ms);
        let y = z - self.x[0];
        let s = self.p[0][0] + r;
        // Chi-square gate with 1 degree of freedom at about 99.7 % (3 sigma).
        if y * y / s > 9.0 {
            self.rejected += 1;
            // Inflate uncertainty slightly so a real jump is accepted after a few readings.
            self.p[0][0] *= 1.5;
            return false;
        }
        let k0 = self.p[0][0] / s;
        let k1 = self.p[1][0] / s;
        self.x[0] += k0 * y;
        self.x[1] += k1 * y;
        let p = self.p;
        self.p = [
            [(1.0 - k0) * p[0][0], (1.0 - k0) * p[0][1]],
            [p[1][0] - k1 * p[0][0], p[1][1] - k1 * p[0][1]],
        ];
        if self.x[0] < 0.0 {
            self.x[0] = 0.0;
        }
        true
    }

    pub fn estimate(&self) -> Option<Estimate> {
        if !self.initialised {
            return None;
        }
        let sigma = self.p[0][0].max(0.0).sqrt();
        let rel = sigma / self.x[0].max(1.0);
        let level = if sigma < 1.0 || rel < 0.15 {
            ConfidenceLevel::High
        } else if rel < 0.4 {
            ConfidenceLevel::Medium
        } else {
            ConfidenceLevel::Low
        };
        // Positive closing speed = getting closer.
        Some(Estimate {
            distance_m: self.x[0],
            closing_speed_mps: -self.x[1],
            sigma_m: sigma,
            level,
        })
    }
}

/// Exponential smoothing of angles on the unit circle.
#[derive(Clone, Debug, Default)]
pub struct BearingFilter {
    s: f64,
    c: f64,
    initialised: bool,
}

impl BearingFilter {
    pub fn update(&mut self, degrees: f64, alpha: f64) {
        let r = degrees.to_radians();
        if !self.initialised {
            self.s = r.sin();
            self.c = r.cos();
            self.initialised = true;
        } else {
            self.s = alpha * r.sin() + (1.0 - alpha) * self.s;
            self.c = alpha * r.cos() + (1.0 - alpha) * self.c;
        }
    }
    pub fn degrees(&self) -> Option<f64> {
        self.initialised
            .then(|| self.s.atan2(self.c).to_degrees().rem_euclid(360.0))
    }
    /// 0 = readings disagree completely, 1 = perfectly consistent.
    pub fn consistency(&self) -> f64 {
        (self.s * self.s + self.c * self.c).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{Rng, SeedableRng};
    use rand_chacha::ChaCha8Rng;

    fn gaussian(rng: &mut ChaCha8Rng) -> f64 {
        // Box-Muller.
        let u1: f64 = rng.gen_range(1e-12..1.0);
        let u2: f64 = rng.gen();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }

    #[test]
    fn path_loss_roundtrip() {
        let m = PathLossModel::default();
        for d in [1.0, 5.0, 12.4, 30.0] {
            assert!((m.distance(m.rssi(d)) - d).abs() < 1e-9);
        }
        assert!(m.variance_at(20.0) > m.variance_at(2.0));
    }

    #[test]
    fn fused_rssi_beats_raw_rssi() {
        // Walk from 40 m to 2 m at 1 m/s, RSSI every 200 ms with 6 dB noise.
        let model = PathLossModel::default();
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        let mut f = RangeFilter::new(model);
        let (mut raw_se, mut fused_se, mut n) = (0.0, 0.0, 0.0);
        for step in 0..190 {
            let t = step as u64 * 200;
            let truth = 40.0 - step as f64 * 0.2;
            let rssi = model.rssi(truth) + model.sigma_db * gaussian(&mut rng);
            f.update_rssi(rssi, t);
            if step > 20 {
                let raw = model.distance(rssi);
                raw_se += (raw - truth).powi(2);
                fused_se += (f.estimate().unwrap().distance_m - truth).powi(2);
                n += 1.0;
            }
        }
        let (raw_rmse, fused_rmse) = ((raw_se / n).sqrt(), (fused_se / n).sqrt());
        assert!(
            fused_rmse < raw_rmse * 0.6,
            "raw {raw_rmse:.2} m, fused {fused_rmse:.2} m"
        );
    }

    #[test]
    fn uwb_takes_over_when_available() {
        let mut f = RangeFilter::new(PathLossModel::default());
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        for i in 0..20 {
            f.update_rssi(
                PathLossModel::default().rssi(6.0) + 6.0 * gaussian(&mut rng),
                i * 100,
            );
        }
        for i in 20..40 {
            f.update_distance(5.0 + 0.1 * gaussian(&mut rng), Source::Uwb, i * 100);
        }
        let e = f.estimate().unwrap();
        assert!((e.distance_m - 5.0).abs() < 0.3, "{e:?}");
        assert_eq!(e.level, ConfidenceLevel::High);
    }

    #[test]
    fn outliers_rejected() {
        let mut f = RangeFilter::new(PathLossModel::default());
        for i in 0..30 {
            f.update_distance(10.0, Source::ChannelSounding, i * 100);
        }
        assert!(
            !f.update_distance(60.0, Source::ChannelSounding, 3_100),
            "a 50 m jump in 100 ms is rejected"
        );
        assert!((f.estimate().unwrap().distance_m - 10.0).abs() < 0.5);
        assert_eq!(f.rejected, 1);
    }

    #[test]
    fn closing_speed_sign() {
        let mut f = RangeFilter::new(PathLossModel::default());
        for i in 0..50 {
            f.update_distance(30.0 - i as f64 * 0.1, Source::Uwb, i * 100);
        }
        let e = f.estimate().unwrap();
        assert!(
            e.closing_speed_mps > 0.5,
            "approaching at about 1 m/s: {e:?}"
        );
    }

    #[test]
    fn bearing_wraparound() {
        let mut b = BearingFilter::default();
        b.update(359.0, 0.5);
        b.update(1.0, 0.5);
        let d = b.degrees().unwrap();
        assert!(!(1.0..=359.0).contains(&d), "{d}");
        assert!(b.consistency() > 0.99);
    }
}
