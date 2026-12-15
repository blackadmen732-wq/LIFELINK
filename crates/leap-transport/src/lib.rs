//! # leap-transport
//!
//! LEAP's routing logic never talks to a radio directly. It talks to the
//! [`Transport`] trait, implemented natively on each platform:
//!
//! | Link | Android | iOS |
//! |---|---|---|
//! | BLE control | Nearby Connections / BluetoothLeAdvertiser | CoreBluetooth |
//! | Bluetooth data | Nearby Connections | MultipeerConnectivity |
//! | Wi-Fi Direct | Nearby Connections (bandwidth upgrade) / WifiP2pManager | n/a |
//! | Wi-Fi Aware | WifiAwareManager | Wi-Fi Aware framework (iOS 26, entitlement) |
//! | Local Wi-Fi | sockets on the LAN | Network.framework |
//! | Internet | optional relay service | optional relay service |
//!
//! Those native adapters are **not** in this crate: they need real radios.
//! This crate provides the shared model of what each link can do, a framing
//! format, and [`memory::MemoryHub`], an in-process transport used by tests.

pub mod frame;
pub mod memory;

use leap_core::{NodeId, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LinkKind {
    BleControl,
    BluetoothData,
    WifiDirect,
    WifiAware,
    LocalWifi,
    Internet,
}

/// What a link can roughly deliver. The default numbers are **planning
/// assumptions** for scheduling decisions, not measurements; the platform
/// layer should replace them with live estimates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkProfile {
    pub kind: LinkKind,
    /// Effective application throughput in bits per second.
    pub throughput_bps: u64,
    /// Time to bring the link up if it is not already connected.
    pub setup_ms: u64,
    /// Relative energy cost per megabyte (1.0 = BLE baseline).
    pub energy_per_mb: f64,
    /// Largest frame the link carries in one write.
    pub max_frame: usize,
    /// Whether the link is already connected (setup cost already paid).
    pub connected: bool,
}

impl LinkKind {
    pub fn default_profile(self) -> LinkProfile {
        let (throughput_bps, setup_ms, energy_per_mb, max_frame) = match self {
            LinkKind::BleControl => (250_000, 300, 1.0, 512),
            LinkKind::BluetoothData => (500_000, 1_500, 1.5, 64 * 1024),
            LinkKind::WifiDirect => (20_000_000, 4_000, 0.4, 256 * 1024),
            LinkKind::WifiAware => (20_000_000, 2_500, 0.4, 256 * 1024),
            LinkKind::LocalWifi => (50_000_000, 500, 0.3, 256 * 1024),
            LinkKind::Internet => (5_000_000, 800, 0.8, 256 * 1024),
        };
        LinkProfile {
            kind: self,
            throughput_bps,
            setup_ms,
            energy_per_mb,
            max_frame,
            connected: false,
        }
    }
}

/// A platform link to nearby peers.
pub trait Transport: Send {
    fn kind(&self) -> LinkKind;
    fn local_id(&self) -> NodeId;
    /// Peers currently reachable on this link.
    fn neighbors(&self) -> Vec<NodeId>;
    fn send(&self, to: NodeId, frame: &[u8]) -> Result<()>;
    /// Drain received frames.
    fn poll(&self) -> Vec<(NodeId, Vec<u8>)>;
}
