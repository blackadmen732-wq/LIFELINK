//! Idealised density model: how many active LIFELINK peers each phone sees.
//!
//! Devices are assumed spread uniformly at random (a Poisson field), so the
//! number of neighbours within radius `r` is Poisson with mean
//! `λ = active · π r² / area`. Real crowds cluster (stages, bars, exits), which
//! raises density in places and leaves gaps elsewhere; the simulator is where
//! that is studied. This model only sizes the problem.

#[derive(Clone, Copy, Debug)]
pub struct DensityModel {
    pub attendance: f64,
    /// Fraction of attendees who installed LIFELINK.
    pub install_rate: f64,
    /// Fraction of installed phones actively participating.
    pub active_rate: f64,
    /// Effective radio radius, metres.
    pub radius_m: f64,
    /// Venue area, square metres (1 hectare = 10,000 m²).
    pub area_m2: f64,
}

impl DensityModel {
    /// The worked example from the LIFELINK plan: 50,000 people, 5 % install,
    /// 50 % active, 20 m radius, 25 hectares.
    pub fn plan_example() -> Self {
        DensityModel {
            attendance: 50_000.0,
            install_rate: 0.05,
            active_rate: 0.5,
            radius_m: 20.0,
            area_m2: 250_000.0,
        }
    }
    pub fn active_devices(&self) -> f64 {
        self.attendance * self.install_rate * self.active_rate
    }
    /// Mean number of active peers in range of one device.
    pub fn expected_peers(&self) -> f64 {
        self.active_devices() * std::f64::consts::PI * self.radius_m.powi(2) / self.area_m2
    }
    /// Probability that a device has no active peer in range at a given moment.
    pub fn p_isolated(&self) -> f64 {
        (-self.expected_peers()).exp()
    }
    /// Install rate needed for `target` expected peers, other things equal.
    pub fn install_rate_for(&self, target_peers: f64) -> f64 {
        let per_install =
            self.attendance * self.active_rate * std::f64::consts::PI * self.radius_m.powi(2)
                / self.area_m2;
        target_peers / per_install
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reproduces_plan_example() {
        let m = DensityModel::plan_example();
        assert!((m.active_devices() - 1_250.0).abs() < 1e-9);
        let plan = 1_250.0 * std::f64::consts::PI * 20.0 * 20.0 / 250_000.0; // about 6.3
        assert!(
            (m.expected_peers() - plan).abs() < 0.01,
            "{}",
            m.expected_peers()
        );
        assert!(m.p_isolated() < 0.002);
        // Halve the radius in a packed crowd: a quarter of the peers.
        let tight = DensityModel {
            radius_m: 10.0,
            ..m
        };
        assert!((tight.expected_peers() - m.expected_peers() / 4.0).abs() < 1e-9);
        assert!((m.install_rate_for(3.0) - 0.05 * 3.0 / m.expected_peers()).abs() < 1e-9);
    }
}
