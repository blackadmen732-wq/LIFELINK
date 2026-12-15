//! Authorized internet gateways.
//!
//! A phone that has internet *and whose owner switched gateway relaying on*
//! forwards other people's sealed LEAP packets to a rendezvous mailbox. It
//! never carries their general traffic and cannot read what it forwards
//! (AEGIS). The owner sets limits once (daily data, battery floor, Wi-Fi only)
//! instead of approving each message.

#[derive(Clone, Copy, Debug)]
pub struct GatewayPolicy {
    pub enabled: bool,
    pub daily_bytes: u64,
    pub min_battery: f64,
    /// Only on unmetered connections (Wi-Fi), never on cellular data.
    pub unmetered_only: bool,
    /// Largest single packet forwarded (keeps gateways to messages, not video).
    pub max_packet_bytes: u64,
}

impl Default for GatewayPolicy {
    /// Off until the owner turns it on.
    fn default() -> Self {
        GatewayPolicy {
            enabled: false,
            daily_bytes: 50 * 1024 * 1024,
            min_battery: 0.3,
            unmetered_only: true,
            max_packet_bytes: 256 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatewayDecision {
    Forward,
    Disabled,
    NoInternet,
    MeteredConnection,
    LowBattery,
    TooLarge,
    DailyLimitReached,
}

#[derive(Clone, Debug, Default)]
pub struct GatewayLedger {
    day: u64,
    used: u64,
    pub forwarded_packets: u64,
}

const DAY_MS: u64 = 86_400_000;

impl GatewayLedger {
    pub fn check(
        &mut self,
        p: &GatewayPolicy,
        bytes: u64,
        online: bool,
        metered: bool,
        battery: f64,
        now_ms: u64,
    ) -> GatewayDecision {
        if now_ms / DAY_MS != self.day {
            self.day = now_ms / DAY_MS;
            self.used = 0;
        }
        if !p.enabled {
            GatewayDecision::Disabled
        } else if !online {
            GatewayDecision::NoInternet
        } else if metered && p.unmetered_only {
            GatewayDecision::MeteredConnection
        } else if battery < p.min_battery {
            GatewayDecision::LowBattery
        } else if bytes > p.max_packet_bytes {
            GatewayDecision::TooLarge
        } else if self.used + bytes > p.daily_bytes {
            GatewayDecision::DailyLimitReached
        } else {
            self.used += bytes;
            self.forwarded_packets += 1;
            GatewayDecision::Forward
        }
    }
    pub fn used_today(&self) -> u64 {
        self.used
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_owner_limits() {
        let mut l = GatewayLedger::default();
        let off = GatewayPolicy::default();
        assert_eq!(
            l.check(&off, 1_000, true, false, 1.0, 0),
            GatewayDecision::Disabled
        );
        let p = GatewayPolicy {
            enabled: true,
            daily_bytes: 10_000,
            ..off
        };
        assert_eq!(
            l.check(&p, 1_000, false, false, 1.0, 0),
            GatewayDecision::NoInternet
        );
        assert_eq!(
            l.check(&p, 1_000, true, true, 1.0, 0),
            GatewayDecision::MeteredConnection
        );
        assert_eq!(
            l.check(&p, 1_000, true, false, 0.1, 0),
            GatewayDecision::LowBattery
        );
        assert_eq!(
            l.check(&p, 1 << 20, true, false, 1.0, 0),
            GatewayDecision::TooLarge
        );
        for _ in 0..10 {
            assert_eq!(
                l.check(&p, 1_000, true, false, 1.0, 0),
                GatewayDecision::Forward
            );
        }
        assert_eq!(
            l.check(&p, 1_000, true, false, 1.0, 0),
            GatewayDecision::DailyLimitReached
        );
        // Next day the allowance resets.
        assert_eq!(
            l.check(&p, 1_000, true, false, 1.0, DAY_MS + 1),
            GatewayDecision::Forward
        );
    }
}
