//! Bounded route racing.
//!
//! When more than one path to the recipient exists (own internet, a nearby
//! gateway, the local mesh), LEAP may start the same sealed packet on **at most
//! two** of them. The receiver's duplicate suppression (SeenCache/ReplayGuard)
//! shows it once; the **first authenticated ack** (ECHO hash-lock) ends the
//! race and the other attempt is cancelled where it can be.
//!
//! A second route is only started when it is likely to help: the best route is
//! unreliable, or the runner-up is nearly as fast. Racing every path would add
//! load and make the network slower for everyone.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RouteKind {
    DirectInternet,
    Gateway,
    Mesh,
    Anchor,
    Carry,
}

#[derive(Clone, Copy, Debug)]
pub struct RouteOption {
    pub kind: RouteKind,
    /// Estimated time to the recipient, ms.
    pub est_latency_ms: f64,
    /// Estimated probability this route delivers.
    pub reliability: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaceState {
    Running,
    Won(RouteKind),
}

#[derive(Clone, Debug)]
pub struct RouteRace {
    pub started: Vec<RouteKind>,
    pub state: RaceState,
}

pub const MAX_PARALLEL: usize = 2;

impl RouteRace {
    /// Pick the routes to start now.
    pub fn plan(
        mut options: Vec<RouteOption>,
        reliability_floor: f64,
        close_factor: f64,
    ) -> RouteRace {
        options.retain(|o| o.reliability > 0.0 && o.est_latency_ms.is_finite());
        // Expected time including a retry penalty for unreliability.
        options.sort_by(|a, b| {
            (a.est_latency_ms / a.reliability).total_cmp(&(b.est_latency_ms / b.reliability))
        });
        let mut started = Vec::new();
        if let Some(best) = options.first() {
            started.push(best.kind);
            if let Some(second) = options.get(1) {
                let unreliable = best.reliability < reliability_floor;
                let close = second.est_latency_ms <= best.est_latency_ms * close_factor;
                if (unreliable || close) && started.len() < MAX_PARALLEL {
                    started.push(second.kind);
                }
            }
        }
        RouteRace {
            started,
            state: RaceState::Running,
        }
    }

    /// A verified ack arrived via `kind`. Returns the attempts to cancel.
    pub fn on_ack(&mut self, kind: RouteKind) -> Vec<RouteKind> {
        if self.state != RaceState::Running {
            return Vec::new();
        }
        self.state = RaceState::Won(kind);
        self.started
            .iter()
            .copied()
            .filter(|k| *k != kind)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt(kind: RouteKind, ms: f64, rel: f64) -> RouteOption {
        RouteOption {
            kind,
            est_latency_ms: ms,
            reliability: rel,
        }
    }

    #[test]
    fn races_at_most_two_and_first_ack_wins() {
        let mut r = RouteRace::plan(
            vec![
                opt(RouteKind::Mesh, 1600.0, 0.9),
                opt(RouteKind::Gateway, 420.0, 0.8),
                opt(RouteKind::Carry, 60_000.0, 0.99),
            ],
            0.9,
            1.5,
        );
        // Gateway is fastest but below the reliability floor: mesh races it.
        assert_eq!(r.started, vec![RouteKind::Gateway, RouteKind::Mesh]);
        assert_eq!(r.on_ack(RouteKind::Gateway), vec![RouteKind::Mesh]);
        assert!(
            r.on_ack(RouteKind::Mesh).is_empty(),
            "later acks change nothing"
        );
        assert_eq!(r.state, RaceState::Won(RouteKind::Gateway));
    }

    #[test]
    fn no_race_when_best_is_reliable_and_clearly_faster() {
        let r = RouteRace::plan(
            vec![
                opt(RouteKind::DirectInternet, 200.0, 0.99),
                opt(RouteKind::Mesh, 1600.0, 0.9),
            ],
            0.9,
            1.5,
        );
        assert_eq!(r.started, vec![RouteKind::DirectInternet]);
    }

    #[test]
    fn nothing_available() {
        let r = RouteRace::plan(vec![opt(RouteKind::Gateway, 400.0, 0.0)], 0.9, 1.5);
        assert!(r.started.is_empty());
    }
}
