//! # leap-node
//!
//! Wires every LEAP subsystem into one engine with a small API:
//!
//! ```text
//!  app ──send_text()──▶ AEGIS seal ─▶ VAULT (queued, shown as "sent" instantly)
//!                                         │
//!  radio ◀── drain_for(peer) ◀── RELAY decides per packet (Direct/Express/Pulse/Carry)
//!  radio ──▶ on_frame(peer) ──▶ SENTINEL admit ─▶ validate ─▶ mine?  ─▶ AEGIS open ─▶ app event
//!                                                          └▶ relay? ─▶ VAULT store
//!  acks spread as tiny anti-packets (ECHO) and purge copies everywhere they land.
//! ```
//!
//! An encounter between two phones is: both send [`LeapNode::hello`] (a
//! summary of what they hold, their acks, their best delivery predictabilities
//! and who they are connected to), then each sends [`LeapNode::drain_for`].
//! The platform layer just moves opaque frames over whatever link VELOCITY chose.

mod body;

use std::collections::HashMap;
use std::sync::Arc;

use leap_aegis::ReplayGuard;
use leap_beacon::NeighborTable;
use leap_core::packet::PacketSpec;
use leap_core::{
    AckBody, Clock, LeapError, MessageId, NodeId, Packet, PacketKind, Priority, Result, SeenCache,
};
use leap_echo::{AckTable, DeliveryStatus, Outbox};
use leap_identity::{ContactBook, ContactCard, Identity};
use leap_media::{Accepted, Reassembler, Tier};
use leap_relay::{
    Decision, LeapCost, LinkEstimate, MsgView, PeerView, Predictability, ProphetParams,
    RoutingPolicy, Utility,
};
use leap_sentinel::{Admission, CrowdLevel, ResourcePolicy, Sentinel, SentinelConfig};
use leap_vault::{PutOutcome, Vault};
use prost::Message;

pub use body::Content;
use body::{Body, LinkFrame, PeerEntry, Summary};
pub use leap_echo::DeliveryStatus as Status;
pub use leap_media::Tier as MediaTier;

#[derive(Clone, Debug)]
pub struct NodeConfig {
    pub vault_bytes: usize,
    pub default_lifetime_ms: u64,
    pub max_acks: usize,
    pub sentinel: SentinelConfig,
}

impl Default for NodeConfig {
    fn default() -> Self {
        NodeConfig {
            vault_bytes: 16 * 1024 * 1024,
            default_lifetime_ms: 6 * 3600 * 1000,
            max_acks: 50_000,
            sentinel: SentinelConfig::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A message for this user arrived and was authenticated.
    Received {
        from: NodeId,
        id: MessageId,
        content: Content,
        hops: u32,
    },
    /// Progress on an incoming photo / video / voice note.
    MediaProgress {
        from: NodeId,
        media_id: [u8; 16],
        best_tier: Option<Tier>,
        original_progress: f64,
    },
    /// One of our messages was proven delivered.
    Delivered { id: MessageId },
    /// One of our messages expired undelivered.
    Expired { id: MessageId },
    /// A frame was refused (shown in diagnostics, never to the user as a message).
    Dropped { from: NodeId, reason: String },
}

struct PeerState {
    holds: std::collections::HashSet<MessageId>,
    acks: std::collections::HashSet<MessageId>,
    predictability: HashMap<NodeId, f64>,
    neighbors: std::collections::HashSet<NodeId>,
    relay_willing: bool,
}

struct MediaInbox {
    from: NodeId,
    reassembler: Reassembler,
}

pub struct LeapNode {
    identity: Identity,
    clock: Arc<dyn Clock>,
    cfg: NodeConfig,
    contacts: ContactBook,
    vault: Vault,
    relay_seen: SeenCache,
    replay: ReplayGuard,
    acks: AckTable,
    ack_dst: HashMap<MessageId, NodeId>,
    outbox: Outbox,
    policy: LeapCost,
    prophet: Predictability<NodeId>,
    neighbors: NeighborTable,
    sentinel: Sentinel,
    pub resources: ResourcePolicy,
    peers: HashMap<NodeId, PeerState>,
    media: HashMap<[u8; 16], MediaInbox>,
    pending_chunks: Vec<(NodeId, leap_media::Chunk)>,
    pub stats: NodeStats,
}

#[derive(Clone, Debug, Default)]
pub struct NodeStats {
    pub packets_sent: u64,
    pub bytes_sent: u64,
    pub relayed_stored: u64,
    pub purged_by_ack: u64,
}

struct Util<'a> {
    me: &'a Predictability<NodeId>,
    peer: Option<&'a PeerState>,
}

impl Utility<NodeId> for Util<'_> {
    fn mine(&self, dst: &NodeId) -> f64 {
        self.me.get(dst)
    }
    fn peers(&self, dst: &NodeId) -> f64 {
        self.peer
            .and_then(|p| p.predictability.get(dst).copied())
            .unwrap_or(0.0)
    }
}

impl LeapNode {
    pub fn new(identity: Identity, clock: Arc<dyn Clock>, cfg: NodeConfig) -> Self {
        let policy = LeapCost::default();
        let buffer = RoutingPolicy::<NodeId>::buffer_policy(&policy);
        LeapNode {
            identity,
            clock,
            vault: Vault::new(cfg.vault_bytes, buffer),
            relay_seen: SeenCache::new(100_000),
            replay: ReplayGuard::new(100_000),
            acks: AckTable::default(),
            ack_dst: HashMap::new(),
            outbox: Outbox::default(),
            policy,
            prophet: Predictability::new(ProphetParams::default()),
            neighbors: NeighborTable::new(30_000),
            sentinel: Sentinel::new(cfg.sentinel),
            resources: ResourcePolicy::default(),
            contacts: ContactBook::default(),
            peers: HashMap::new(),
            media: HashMap::new(),
            pending_chunks: Vec::new(),
            stats: NodeStats::default(),
            cfg,
        }
    }

    fn now(&self) -> u64 {
        self.clock.now_ms()
    }
    pub fn id(&self) -> NodeId {
        self.identity.node_id()
    }
    pub fn display_name(&self) -> &str {
        self.identity.display_name()
    }
    pub fn contact_card(&self) -> String {
        self.identity.contact_card().encode()
    }
    pub fn contacts(&self) -> &ContactBook {
        &self.contacts
    }
    pub fn vault_len(&self) -> usize {
        self.vault.len()
    }
    pub fn holds(&self, id: &MessageId) -> bool {
        self.vault.contains(id)
    }
    /// The raw stored packet (ciphertext), e.g. to show that a relay cannot read it.
    pub fn stored_packet(&self, id: &MessageId) -> Option<&Packet> {
        self.vault.get(id).map(|s| &s.packet)
    }

    pub fn add_contact(&mut self, card: &str, verified: bool) -> Result<NodeId> {
        let card = ContactCard::decode(card)?;
        if card.public.node_id == self.id() {
            return Err(LeapError::Malformed("cannot add yourself"));
        }
        let now = self.now();
        Ok(self.contacts.add_card(&card, verified, now))
    }

    pub fn status(&self, id: &MessageId) -> Option<DeliveryStatus> {
        self.outbox.status(id)
    }

    pub fn send_text(&mut self, to: NodeId, text: &str) -> Result<MessageId> {
        self.send(to, Content::Text(text.to_string()), Priority::High)
    }

    pub fn send_location(
        &mut self,
        to: NodeId,
        lat: f64,
        lon: f64,
        accuracy_m: f64,
    ) -> Result<MessageId> {
        self.send(
            to,
            Content::Location {
                lat,
                lon,
                accuracy_m,
            },
            Priority::High,
        )
    }

    /// Send a photo/video/voice note already encoded into tiers by the platform codecs.
    /// Returns the manifest's message id first, then one id per chunk.
    pub fn send_media(
        &mut self,
        to: NodeId,
        mime: &str,
        tiers: &[(Tier, &[u8])],
    ) -> Result<Vec<MessageId>> {
        let media_id = MessageId::random().0;
        let (manifest, chunks) =
            leap_media::build(media_id, mime, tiers, leap_media::DEFAULT_CHUNK_BYTES);
        let mut ids = vec![self.send(to, Content::MediaManifest(manifest), Priority::Normal)?];
        for c in chunks {
            let prio = Tier::try_from(c.tier)
                .map(|t| t.priority_for(mime))
                .unwrap_or(Priority::Bulk);
            ids.push(self.send(to, Content::MediaChunk(c), prio)?);
        }
        Ok(ids)
    }

    fn send(&mut self, to: NodeId, content: Content, priority: Priority) -> Result<MessageId> {
        let recipient = self
            .contacts
            .get(&to)
            .ok_or(LeapError::UnknownContact)?
            .public
            .clone();
        let now = self.now();
        let id = MessageId::random();
        let (secret, hash) = leap_echo::new_ack();
        let copies =
            RoutingPolicy::<NodeId>::initial_copies(&self.policy, priority, self.neighbors.count());
        let mut packet = Packet::new(PacketSpec {
            kind: PacketKind::Data,
            id,
            src: self.id(),
            dst: to,
            created_ms: now,
            lifetime_ms: self.cfg.default_lifetime_ms,
            priority,
            copies,
            ack_hash: hash.to_vec(),
        });
        let body = Body::new(content, secret, now);
        packet.payload = leap_aegis::seal(
            &self.identity,
            &recipient,
            &packet.aad(),
            &body.encode_to_vec(),
        )?;
        let expires = packet.expires_ms;
        match self.vault.put(packet, copies, true, now) {
            PutOutcome::Stored { .. } => {}
            _ => return Err(LeapError::StorageFull),
        }
        self.relay_seen.insert(id, expires, now);
        self.outbox.track(id, hash, expires);
        Ok(id)
    }

    /// The platform saw a neighbour (BLE scan result or connection).
    pub fn on_neighbor(&mut self, peer: NodeId, rssi_dbm: f64) {
        let now = self.now();
        if self.neighbors.observe(peer, rssi_dbm, None, now) {
            self.prophet.on_encounter(peer, now);
        }
    }

    pub fn on_neighbor_lost(&mut self, peer: &NodeId) {
        self.peers.remove(peer);
    }

    pub fn crowd_level(&self) -> CrowdLevel {
        CrowdLevel::from_neighbors(self.neighbors.count())
    }

    /// First frame of every encounter: what we hold, acks we know, our top
    /// delivery predictabilities and who we are connected to.
    pub fn hello(&mut self) -> Vec<u8> {
        let now = self.now();
        self.prophet.age(now);
        let summary = Summary {
            holds: self.vault.ids().iter().map(|i| i.0.to_vec()).collect(),
            acks: self.acks.iter().map(|(id, _)| id.0.to_vec()).collect(),
            predictability: self
                .prophet
                .top(32)
                .into_iter()
                .map(|(n, p)| PeerEntry {
                    node: n.0.to_vec(),
                    p: p as f32,
                })
                .collect(),
            neighbors: self.neighbors.ids().iter().map(|n| n.0.to_vec()).collect(),
            relay_willing: self.resources.may_relay(),
        };
        LinkFrame {
            summary: Some(summary),
            packet: Vec::new(),
        }
        .encode_to_vec()
    }

    /// Frames to send to `peer`, within `budget_bytes`. Requires the peer's hello first.
    pub fn drain_for(&mut self, peer: NodeId, budget_bytes: usize) -> Vec<Vec<u8>> {
        let now = self.now();
        self.vault.purge_expired(now);
        let Some(peer_state) = self.peers.get(&peer) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut used = 0usize;

        // 1. Acks first (Control priority): tiny, and each one frees space everywhere.
        let ack_ids: Vec<MessageId> = self
            .acks
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !peer_state.acks.contains(id))
            .collect();
        let mut sent_acks = Vec::new();
        for id in ack_ids {
            let (secret, expires) = *self.acks.get(&id).unwrap();
            let mut p = Packet::new(PacketSpec {
                kind: PacketKind::Ack,
                id,
                src: self.id(),
                dst: self.ack_dst.get(&id).copied().unwrap_or_default(),
                created_ms: now.min(expires.saturating_sub(1)),
                lifetime_ms: expires.saturating_sub(now).max(1),
                priority: Priority::Control,
                copies: 1,
                ack_hash: Vec::new(),
            });
            p.payload = AckBody {
                message_id: id.0.to_vec(),
                secret: secret.to_vec(),
            }
            .encode_to_vec();
            let f = LinkFrame {
                summary: None,
                packet: p.to_bytes(),
            }
            .encode_to_vec();
            if used + f.len() > budget_bytes {
                break;
            }
            used += f.len();
            out.push(f);
            sent_acks.push(id);
        }

        // 2. Data in priority order, each decided by the LEAP router.
        let util = Util {
            me: &self.prophet,
            peer: Some(peer_state),
        };
        let link = LinkEstimate {
            congestion: match self.crowd_level() {
                CrowdLevel::Sparse => 0.0,
                CrowdLevel::Normal => 0.2,
                CrowdLevel::Crowded => 0.6,
                CrowdLevel::Extreme => 0.9,
            },
            battery: self.resources.battery,
            ..LinkEstimate::default()
        };
        let view = PeerView {
            id: peer,
            may_relay: peer_state.relay_willing,
            connected_to_dst: false,
            link,
        };
        let mut actions: Vec<(MessageId, Decision)> = Vec::new();
        for id in self.vault.forwarding_order(true) {
            if peer_state.holds.contains(&id)
                || peer_state.acks.contains(&id)
                || self.acks.contains(&id)
            {
                continue;
            }
            let s = self.vault.get(&id).unwrap();
            let dst = s.packet.dst_id();
            let pv = PeerView {
                connected_to_dst: peer_state.neighbors.contains(&dst),
                ..view
            };
            let mv = MsgView {
                dst,
                priority: s.packet.priority(),
                copies: s.copies,
                size_bytes: s.size as u32,
                ttl_left_ms: s.packet.expires_ms.saturating_sub(now),
            };
            let d = self.policy.decide(&mv, &pv, &util);
            if d != Decision::Skip {
                actions.push((id, d));
            }
        }
        let mut handed = Vec::new();
        for (id, d) in actions {
            let s = self.vault.get(&id).unwrap();
            let give = match d {
                Decision::Deliver => 1,
                Decision::Replicate { give, .. } => give,
                Decision::Handoff => s.copies,
                Decision::Skip => continue,
            };
            let Some(fwd) = s.packet.forwarded(give) else {
                continue;
            };
            let f = LinkFrame {
                summary: None,
                packet: fwd.to_bytes(),
            }
            .encode_to_vec();
            if used + f.len() > budget_bytes {
                break;
            }
            used += f.len();
            out.push(f);
            let own = s.own;
            match d {
                Decision::Replicate { keep, .. } => self.vault.get_mut(&id).unwrap().copies = keep,
                Decision::Deliver | Decision::Handoff => {
                    // Own messages stay queued until an ack proves delivery; a
                    // relay's handed-off copy is no longer its responsibility.
                    if !own || d == Decision::Handoff {
                        self.vault.remove(&id);
                    }
                }
                Decision::Skip => {}
            }
            if own {
                self.outbox.mark_sent(&id);
            }
            handed.push(id);
        }
        if let Some(ps) = self.peers.get_mut(&peer) {
            ps.holds.extend(handed);
            ps.acks.extend(sent_acks);
        }
        self.stats.packets_sent += out.len() as u64;
        self.stats.bytes_sent += used as u64;
        out
    }

    /// Handle one frame received from `from`.
    pub fn on_frame(&mut self, from: NodeId, frame: &[u8]) -> Vec<Event> {
        let now = self.now();
        match self.sentinel.admit(from, frame.len(), now) {
            Admission::Accept => {}
            other => {
                return vec![Event::Dropped {
                    from,
                    reason: format!("{other:?}"),
                }]
            }
        }
        let lf = match LinkFrame::decode(frame) {
            Ok(f) => f,
            Err(_) => {
                self.sentinel.strike(from, now);
                return vec![Event::Dropped {
                    from,
                    reason: "undecodable frame".into(),
                }];
            }
        };
        if let Some(s) = lf.summary {
            self.on_summary(from, s);
            return Vec::new();
        }
        match self.on_packet(from, &lf.packet) {
            Ok(ev) => ev,
            Err(e) => {
                if !matches!(e, LeapError::Duplicate | LeapError::Expired) {
                    self.sentinel.strike(from, now);
                }
                vec![Event::Dropped {
                    from,
                    reason: e.to_string(),
                }]
            }
        }
    }

    fn on_summary(&mut self, from: NodeId, s: Summary) {
        let now = self.now();
        if self.neighbors.observe(from, -70.0, None, now) {
            self.prophet.on_encounter(from, now);
        }
        let entries: Vec<(NodeId, f64)> = s
            .predictability
            .iter()
            .filter_map(|e| NodeId::from_slice(&e.node).ok().map(|n| (n, e.p as f64)))
            .collect();
        let me = self.id();
        self.prophet.transitive(from, &entries, me);
        let ids = |v: &Vec<Vec<u8>>| {
            v.iter()
                .filter_map(|b| MessageId::from_slice(b).ok())
                .collect()
        };
        self.peers.insert(
            from,
            PeerState {
                holds: ids(&s.holds),
                acks: ids(&s.acks),
                predictability: entries.into_iter().collect(),
                neighbors: s
                    .neighbors
                    .iter()
                    .filter_map(|b| NodeId::from_slice(b).ok())
                    .collect(),
                relay_willing: s.relay_willing,
            },
        );
    }

    fn on_packet(&mut self, from: NodeId, bytes: &[u8]) -> Result<Vec<Event>> {
        let now = self.now();
        let packet = Packet::from_bytes(bytes)?;
        packet.validate(now)?;
        let id = packet.message_id();
        if let Some(ps) = self.peers.get_mut(&from) {
            ps.holds.insert(id);
        }
        match packet.kind() {
            PacketKind::Ack => self.on_ack(&packet),
            PacketKind::Data if packet.dst_id() == self.id() => self.on_own_data(packet),
            PacketKind::Data => {
                if self.relay_seen.contains(&id, now) || self.acks.contains(&id) {
                    return Err(LeapError::Duplicate);
                }
                if !self.resources.may_relay() {
                    return Ok(vec![Event::Dropped {
                        from,
                        reason: "relaying disabled".into(),
                    }]);
                }
                let (expires, copies) = (packet.expires_ms, packet.copies);
                match self.vault.put(packet, copies, false, now) {
                    PutOutcome::Stored { .. } => {
                        self.relay_seen.insert(id, expires, now);
                        self.stats.relayed_stored += 1;
                        Ok(Vec::new())
                    }
                    PutOutcome::Duplicate => Err(LeapError::Duplicate),
                    PutOutcome::Rejected => Err(LeapError::StorageFull),
                }
            }
        }
    }

    fn on_ack(&mut self, packet: &Packet) -> Result<Vec<Event>> {
        let now = self.now();
        let body = AckBody::decode(packet.payload.as_slice())?;
        let id = MessageId::from_slice(&body.message_id)?;
        let secret: [u8; 16] = body
            .secret
            .as_slice()
            .try_into()
            .map_err(|_| LeapError::Malformed("ack secret"))?;
        let mut events = Vec::new();
        if let Some(stored) = self.vault.get(&id) {
            if !leap_echo::verify(&secret, &stored.packet.ack_hash) {
                return Err(LeapError::Crypto("forged ack"));
            }
            self.vault.remove(&id);
            self.stats.purged_by_ack += 1;
        }
        if self.outbox.on_ack(&id, &secret, now) {
            events.push(Event::Delivered { id });
        }
        if !self.acks.contains(&id) {
            self.acks.purge(now);
            if self.acks.len() < self.cfg.max_acks {
                self.acks.insert(id, secret, packet.expires_ms);
                self.ack_dst.insert(id, packet.dst_id());
            }
        }
        Ok(events)
    }

    fn on_own_data(&mut self, packet: Packet) -> Result<Vec<Event>> {
        let now = self.now();
        let src = packet.src_id();
        let sender = self
            .contacts
            .get(&src)
            .ok_or(LeapError::UnknownContact)?
            .public
            .clone();
        let plain = leap_aegis::open(&self.identity, &sender, &packet.aad(), &packet.payload)?;
        let body = Body::decode(plain.as_slice())?;
        let secret: [u8; 16] = body
            .ack_secret
            .as_slice()
            .try_into()
            .map_err(|_| LeapError::Malformed("ack secret"))?;
        if !leap_echo::verify(&secret, &packet.ack_hash) {
            return Err(LeapError::Crypto("ack commitment mismatch"));
        }
        let id = packet.message_id();
        // Acknowledge even duplicates: the earlier ack may not have reached anyone.
        if !self.acks.contains(&id) {
            self.acks.insert(id, secret, packet.expires_ms);
            self.ack_dst.insert(id, src);
        }
        self.replay.check(id, packet.expires_ms, now)?;
        let content = body.content()?;
        let hops = packet.hop_count;
        match content {
            Content::MediaManifest(m) => {
                let media_id: [u8; 16] = m
                    .media_id
                    .as_slice()
                    .try_into()
                    .map_err(|_| LeapError::Malformed("media id"))?;
                let r = Reassembler::new(m.clone())?;
                self.media.insert(
                    media_id,
                    MediaInbox {
                        from: src,
                        reassembler: r,
                    },
                );
                let mut ev = vec![Event::Received {
                    from: src,
                    id,
                    content: Content::MediaManifest(m),
                    hops,
                }];
                let pending = std::mem::take(&mut self.pending_chunks);
                for (f, c) in pending {
                    if c.media_id.as_slice() == media_id {
                        ev.extend(self.on_chunk(f, c));
                    } else {
                        self.pending_chunks.push((f, c));
                    }
                }
                Ok(ev)
            }
            Content::MediaChunk(c) => Ok(self.on_chunk(src, c)),
            other => Ok(vec![Event::Received {
                from: src,
                id,
                content: other,
                hops,
            }]),
        }
    }

    fn on_chunk(&mut self, from: NodeId, c: leap_media::Chunk) -> Vec<Event> {
        let Ok(media_id) = <[u8; 16]>::try_from(c.media_id.as_slice()) else {
            return Vec::new();
        };
        match self.media.get_mut(&media_id) {
            Some(inbox) if inbox.from == from => match inbox.reassembler.accept(&c) {
                Ok(Accepted::New { .. }) => vec![Event::MediaProgress {
                    from,
                    media_id,
                    best_tier: inbox.reassembler.best_complete(),
                    original_progress: inbox.reassembler.progress(Tier::Original),
                }],
                Ok(Accepted::Duplicate) => Vec::new(),
                Err(e) => vec![Event::Dropped {
                    from,
                    reason: e.to_string(),
                }],
            },
            Some(_) => vec![Event::Dropped {
                from,
                reason: "chunk from wrong sender".into(),
            }],
            None => {
                // Chunk overtook its manifest (different paths). Keep a bounded number.
                if self.pending_chunks.len() < 4096 {
                    self.pending_chunks.push((from, c));
                }
                Vec::new()
            }
        }
    }

    /// Assembled bytes of a completed tier.
    pub fn media_bytes(&self, media_id: &[u8; 16], tier: Tier) -> Option<Vec<u8>> {
        self.media.get(media_id)?.reassembler.assemble(tier)
    }

    /// Periodic housekeeping (call every few seconds).
    pub fn tick(&mut self) -> Vec<Event> {
        let now = self.now();
        self.vault.purge_expired(now);
        self.acks.purge(now);
        self.relay_seen.purge(now);
        for gone in self.neighbors.expire(now) {
            self.peers.remove(&gone);
        }
        self.outbox
            .expire(now)
            .into_iter()
            .map(|id| Event::Expired { id })
            .collect()
    }
}

/// Run one full encounter between two in-process nodes (tests, demos, FFI demo).
pub fn encounter(
    a: &mut LeapNode,
    b: &mut LeapNode,
    budget_bytes: usize,
) -> (Vec<Event>, Vec<Event>) {
    let (ha, hb) = (a.hello(), b.hello());
    let (ida, idb) = (a.id(), b.id());
    let mut ea = a.on_frame(idb, &hb);
    let mut eb = b.on_frame(ida, &ha);
    for f in a.drain_for(idb, budget_bytes) {
        eb.extend(b.on_frame(ida, &f));
    }
    for f in b.drain_for(ida, budget_bytes) {
        ea.extend(a.on_frame(idb, &f));
    }
    (ea, eb)
}
