//! # VELOCITY
//!
//! Performance decisions that do not depend on routing:
//!
//! * [`select_transport`]: pick the link that finishes a transfer soonest for
//!   acceptable energy (tiny control packets stay on BLE; photos move to Wi-Fi).
//! * [`PriorityScheduler`]: keeps chat responsive during big transfers
//!   without ever starving those transfers.
//! * [`estimate`]: the transfer-time arithmetic, including pipelined
//!   (cut-through) multi-hop forwarding.

pub mod contact;
pub mod estimate;
pub mod scheduler;

pub use contact::{deadline_score, safe_budget_bytes, ContactPredictor};
pub use estimate::{multihop_ms, transfer_ms};
pub use scheduler::PriorityScheduler;

use leap_core::Priority;
use leap_transport::LinkProfile;

/// Inputs that change the trade-off between speed and battery.
#[derive(Clone, Copy, Debug)]
pub struct SelectionContext {
    /// 0.0 to 1.0.
    pub battery: f64,
    pub charging: bool,
    pub priority: Priority,
}

/// Choose the link with the lowest cost = time + energy penalty.
/// The energy weight rises sharply as the battery drains.
pub fn select_transport(
    bytes: usize,
    links: &[LinkProfile],
    ctx: SelectionContext,
) -> Option<LinkProfile> {
    let energy_weight_ms_per_unit = if ctx.charging {
        0.0
    } else if ctx.battery < 0.15 {
        4_000.0
    } else if ctx.battery < 0.4 {
        1_000.0
    } else {
        200.0
    };
    // Urgent traffic tolerates more energy cost for speed.
    let urgency = match ctx.priority {
        Priority::Control | Priority::High => 0.5,
        Priority::Normal => 1.0,
        Priority::Background | Priority::Bulk => 1.5,
    };
    links
        .iter()
        .filter(|l| bytes <= l.max_frame || l.max_frame >= 64 * 1024)
        .map(|l| {
            let t = transfer_ms(bytes, l) as f64;
            let mb = bytes as f64 / 1_048_576.0;
            let cost = t + urgency * energy_weight_ms_per_unit * mb * l.energy_per_mb;
            (cost, *l)
        })
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(_, l)| l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use leap_transport::LinkKind;

    fn ctx(p: Priority) -> SelectionContext {
        SelectionContext {
            battery: 0.8,
            charging: false,
            priority: p,
        }
    }

    #[test]
    fn small_text_stays_on_connected_ble() {
        let mut ble = LinkKind::BleControl.default_profile();
        ble.connected = true;
        let wifi = LinkKind::WifiDirect.default_profile(); // needs 4 s setup
        let pick = select_transport(300, &[ble, wifi], ctx(Priority::High)).unwrap();
        assert_eq!(pick.kind, LinkKind::BleControl);
    }

    #[test]
    fn photo_moves_to_wifi() {
        let mut bt = LinkKind::BluetoothData.default_profile();
        bt.connected = true;
        let wifi = LinkKind::WifiAware.default_profile();
        let pick = select_transport(4_000_000, &[bt, wifi], ctx(Priority::Bulk)).unwrap();
        assert_eq!(pick.kind, LinkKind::WifiAware);
    }
}
