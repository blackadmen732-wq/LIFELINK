//! Transfer-time arithmetic. These are idealised estimates for scheduling and
//! for explaining the design, not measurements.

use leap_transport::LinkProfile;

/// Time to move `bytes` over one link, including setup if not yet connected.
pub fn transfer_ms(bytes: usize, link: &LinkProfile) -> u64 {
    let setup = if link.connected { 0 } else { link.setup_ms };
    setup + (bytes as u128 * 8 * 1000 / link.throughput_bps.max(1) as u128) as u64
}

/// End-to-end time over `hops` identical links with `per_hop_overhead_ms`.
///
/// * Store-and-forward: every relay waits for the whole file, so the full
///   transfer time is paid once per hop.
/// * Pipelined (cut-through): relays forward chunk *k* while receiving chunk
///   *k+1*, so the full transfer is paid once plus one chunk per extra hop.
///   This assumes neighbouring links do not share airtime; on one shared
///   channel the gain shrinks, which is why VELOCITY treats it as best case.
pub fn multihop_ms(
    bytes: usize,
    bps: u64,
    hops: u32,
    per_hop_overhead_ms: u64,
    chunk: usize,
    pipelined: bool,
) -> u64 {
    let full = bytes as u128 * 8 * 1000 / bps.max(1) as u128;
    let one_chunk = chunk.min(bytes) as u128 * 8 * 1000 / bps.max(1) as u128;
    let hops = hops.max(1) as u128;
    let transfer = if pipelined {
        full + one_chunk * (hops - 1)
    } else {
        full * hops
    };
    (transfer + per_hop_overhead_ms as u128 * hops) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_design_examples() {
        // 4 MB at 20 Mbps over one link is about 1.6 s.
        let ms = multihop_ms(4_000_000, 20_000_000, 1, 0, 64 * 1024, false);
        assert_eq!(ms, 1_600);
        // At 0.5 Mbps, 64 s.
        assert_eq!(
            multihop_ms(4_000_000, 500_000, 1, 0, 64 * 1024, false),
            64_000
        );
        // 3 hops store-and-forward with 0.5 s overhead per hop: 6.3 s.
        assert_eq!(
            multihop_ms(4_000_000, 20_000_000, 3, 500, 64 * 1024, false),
            6_300
        );
    }

    #[test]
    fn pipelining_helps_multihop() {
        let sf = multihop_ms(4_000_000, 20_000_000, 3, 500, 64 * 1024, false);
        let pl = multihop_ms(4_000_000, 20_000_000, 3, 500, 64 * 1024, true);
        assert!(pl < sf);
        assert_eq!(pl, 1_600 + 2 * 26 + 1_500);
    }
}
