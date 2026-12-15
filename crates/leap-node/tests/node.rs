//! End-to-end tests of complete LEAP nodes talking through real frames.

use std::sync::Arc;

use leap_core::{ManualClock, MessageId};
use leap_identity::Identity;
use leap_node::{encounter, Content, Event, LeapNode, MediaTier, NodeConfig};

const T0: u64 = 1_800_000_000_000;
const BUDGET: usize = 4 * 1024 * 1024;

fn node(clock: &ManualClock, name: &str) -> LeapNode {
    LeapNode::new(
        Identity::generate(name),
        Arc::new(clock.clone()),
        NodeConfig::default(),
    )
}

fn befriend(a: &mut LeapNode, b: &mut LeapNode) {
    let (ca, cb) = (a.contact_card(), b.contact_card());
    a.add_contact(&cb, true).unwrap();
    b.add_contact(&ca, true).unwrap();
}

fn texts(ev: &[Event]) -> Vec<String> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Received {
                content: Content::Text(t),
                ..
            } => Some(t.clone()),
            _ => None,
        })
        .collect()
}

fn delivered(ev: &[Event], id: MessageId) -> bool {
    ev.contains(&Event::Delivered { id })
}

#[test]
fn direct_text_is_delivered_and_acknowledged() {
    let clock = ManualClock::new(T0);
    let (mut a, mut b) = (node(&clock, "Ama"), node(&clock, "Bo"));
    befriend(&mut a, &mut b);
    let id = a.send_text(b.id(), "meet at the main stage").unwrap();
    let (ea, eb) = encounter(&mut a, &mut b, BUDGET);
    assert_eq!(texts(&eb), vec!["meet at the main stage"]);
    assert!(delivered(&ea, id));
    assert!(matches!(
        a.status(&id),
        Some(leap_node::Status::Delivered { .. })
    ));
}

#[test]
fn multi_hop_store_carry_forward_through_strangers() {
    let clock = ManualClock::new(T0);
    let (mut a, mut r1, mut r2, mut b) = (
        node(&clock, "A"),
        node(&clock, "R1"),
        node(&clock, "R2"),
        node(&clock, "B"),
    );
    befriend(&mut a, &mut b);
    a.send_text(b.id(), "are you near the food court?").unwrap();
    // A and B are never in range. Relays are strangers to both.
    encounter(&mut a, &mut r1, BUDGET);
    clock.advance(20_000);
    encounter(&mut r1, &mut r2, BUDGET);
    clock.advance(20_000);
    let (_, eb) = encounter(&mut r2, &mut b, BUDGET);
    let got: Vec<_> = eb
        .iter()
        .filter_map(|e| {
            if let Event::Received { hops, .. } = e {
                Some(*hops)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(texts(&eb), vec!["are you near the food court?"]);
    assert!(got[0] >= 2, "travelled through relays, hops = {}", got[0]);
}

#[test]
fn relays_cannot_read_and_tampering_is_rejected() {
    let clock = ManualClock::new(T0);
    let (mut a, mut r, mut b) = (node(&clock, "A"), node(&clock, "R"), node(&clock, "B"));
    befriend(&mut a, &mut b);
    let secret = "the gate code is 4471";
    let id = a.send_text(b.id(), secret).unwrap();
    encounter(&mut a, &mut r, BUDGET);
    let stored = r.stored_packet(&id).expect("relay carries it");
    assert!(!stored
        .payload
        .windows(secret.len())
        .any(|w| w == secret.as_bytes()));

    // Tamper with every byte position class: flip one payload byte in transit.
    let mut tampered = stored.clone();
    let n = tampered.payload.len();
    tampered.payload[n / 2] ^= 0x40;
    let hello_r = r.hello();
    b.on_frame(r.id(), &hello_r);
    let frame = leap_node_frame(&tampered);
    let ev = b.on_frame(r.id(), &frame);
    assert!(texts(&ev).is_empty());
    assert!(ev.iter().any(|e| matches!(e, Event::Dropped { .. })));
    // The genuine copy still gets through afterwards.
    let (_, eb) = encounter(&mut r, &mut b, BUDGET);
    assert_eq!(texts(&eb), vec![secret]);
}

/// Wrap a packet in a link frame the way the node does.
fn leap_node_frame(p: &leap_core::Packet) -> Vec<u8> {
    use prost::Message;
    #[derive(Clone, PartialEq, Message)]
    struct LinkFrame {
        #[prost(bytes = "vec", tag = "2")]
        packet: Vec<u8>,
    }
    LinkFrame {
        packet: p.to_bytes(),
    }
    .encode_to_vec()
}

#[test]
fn duplicates_are_shown_once_and_acks_purge_relay_copies() {
    let clock = ManualClock::new(T0);
    let (mut a, mut r1, mut r2, mut b) = (
        node(&clock, "A"),
        node(&clock, "R1"),
        node(&clock, "R2"),
        node(&clock, "B"),
    );
    befriend(&mut a, &mut b);
    let id = a.send_text(b.id(), "once only").unwrap();
    encounter(&mut a, &mut r1, BUDGET);
    encounter(&mut a, &mut r2, BUDGET);
    assert!(
        r1.holds(&id) && r2.holds(&id),
        "copies sprayed to two relays"
    );

    let (_, e1) = encounter(&mut r1, &mut b, BUDGET);
    assert_eq!(texts(&e1).len(), 1);
    assert!(!r1.holds(&id), "delivering relay dropped its copy");
    // R2 now meets B: B already has the message and hands R2 the ack instead.
    let (_, e2) = encounter(&mut r2, &mut b, BUDGET);
    assert!(texts(&e2).is_empty(), "never displayed twice");
    assert!(!r2.holds(&id), "ack purged the second relay's copy");
    assert!(r2.stats.purged_by_ack >= 1);
    // The ack travels back to the sender through a relay.
    let (ea, _) = encounter(&mut a, &mut r2, BUDGET);
    assert!(delivered(&ea, id));
}

#[test]
fn express_hands_to_a_neighbour_of_the_recipient() {
    let clock = ManualClock::new(T0);
    let (mut a, mut r, mut b) = (node(&clock, "A"), node(&clock, "R"), node(&clock, "B"));
    befriend(&mut a, &mut b);
    r.on_neighbor(b.id(), -60.0);
    let id = a.send_text(b.id(), "express").unwrap();
    encounter(&mut a, &mut r, BUDGET);
    assert!(r.holds(&id));
    let (_, eb) = encounter(&mut r, &mut b, BUDGET);
    assert_eq!(texts(&eb), vec!["express"]);
}

#[test]
fn unknown_senders_and_expired_messages() {
    let clock = ManualClock::new(T0);
    let (mut a, mut b, mut stranger) = (node(&clock, "A"), node(&clock, "B"), node(&clock, "X"));
    befriend(&mut a, &mut b);
    // Messages need a contact: no sending to strangers.
    assert!(a.send_text(stranger.id(), "hi").is_err());
    let id = a.send_text(b.id(), "too late").unwrap();
    clock.advance(NodeConfig::default().default_lifetime_ms + 1);
    let ev = a.tick();
    assert!(ev.contains(&Event::Expired { id }));
    let (_, eb) = encounter(&mut a, &mut b, BUDGET);
    assert!(texts(&eb).is_empty());
    let _ = encounter(&mut a, &mut stranger, BUDGET);
}

#[test]
fn photo_preview_arrives_first() {
    let clock = ManualClock::new(T0);
    let (mut a, mut b) = (node(&clock, "A"), node(&clock, "B"));
    befriend(&mut a, &mut b);
    let thumb = vec![1u8; 20_000];
    let original: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
    a.send_media(
        b.id(),
        "image/jpeg",
        &[
            (MediaTier::Thumbnail, &thumb),
            (MediaTier::Original, &original),
        ],
    )
    .unwrap();
    // A short contact: only ~100 KB fits. The preview must be what gets through.
    let (_, eb) = encounter(&mut a, &mut b, 100_000);
    let media_id = eb
        .iter()
        .find_map(|e| {
            if let Event::MediaProgress {
                media_id,
                best_tier,
                ..
            } = e
            {
                best_tier.map(|_| *media_id)
            } else {
                None
            }
        })
        .expect("thumbnail complete in the first short contact");
    assert_eq!(
        b.media_bytes(&media_id, MediaTier::Thumbnail).unwrap(),
        thumb
    );
    assert!(b.media_bytes(&media_id, MediaTier::Original).is_none());
    // Next contact finishes the original; nothing is resent.
    let (_, eb) = encounter(&mut a, &mut b, BUDGET);
    assert!(eb.iter().any(
        |e| matches!(e, Event::MediaProgress { original_progress, .. } if *original_progress >= 1.0)
    ));
    assert_eq!(
        b.media_bytes(&media_id, MediaTier::Original).unwrap(),
        original
    );
}
