//! # leap-simulator
//!
//! A discrete-time crowd simulator that runs the **real** `leap-relay`
//! routing code (the same `RoutingPolicy::decide` and PRoPHET tables the
//! phone node uses) against the classic baselines, on identical mobility and
//! traffic for each seed.
//!
//! ## Model (all assumptions, none measured on phones)
//!
//! * **Mobility**: random waypoint inside a rectangle, 0.5–1.5 m/s, pauses up
//!   to 60 s. Most waypoints are drawn near a few "hotspots" (stages, bars,
//!   exits) so the crowd clusters, as real crowds do.
//! * **Radio**: two phones are in contact within `range_m`. Each phone has an
//!   airtime budget per second shared by everything it sends *and* receives,
//!   divided further as more neighbours compete (`1 + neighbours / 8`). An
//!   established link adds `hop_ms` per hop. A message can cross several hops
//!   within one second (up to `rounds` rounds per step), so fast multi-hop
//!   delivery is possible when a path exists.
//! * **Encounters**: on a new contact both sides exchange a summary of what
//!   they hold (16 B per message, counted as control bytes) and, for policies
//!   that use them, PRoPHET tables (20 B per entry) and acks (40 B each).
//!   During a contact, newly received messages are offered too.
//! * **Traffic**: each person texts friends (groups of 5) and sometimes sends
//!   a photo as one 20 KB preview chunk plus seven 32 KB chunks.
//! * **Battery**: a fraction of phones are on low battery. LEAP's SENTINEL
//!   stops them relaying; the baselines have no such rule (they never did).
//! * **HORIZON gateways** (optional): a fraction of phones have internet and
//!   opted in. For LEAP they count as "connected to every recipient", so
//!   Express hands them a copy; a recipient near any gateway collects it.
//!
//! What it does not model: radio interference beyond the airtime split,
//! connection set-up failures, OS background limits, walls and bodies.
//! Treat results as a comparison between algorithms under the same
//! assumptions, not as predictions of real-world performance.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};

use leap_core::Priority;
use leap_relay::{
    BufferPolicy, Decision, Epidemic, LeapAdaptive, LeapCost, LinkEstimate, MsgView, PeerView,
    Predictability, Prophet, ProphetParams, RoutingPolicy, SprayAndWait, Utility,
};
use leap_sentinel::CrowdLevel;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::Serialize;

/// Fast hasher for u32/u64 keys (simulation only, not exposed to attackers).
#[derive(Default)]
pub struct IdHasher(u64);
impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ *b as u64).wrapping_mul(0x100000001b3);
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.0 = (n as u64).wrapping_mul(0x9E3779B97F4A7C15);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n.wrapping_mul(0x9E3779B97F4A7C15);
    }
}
type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<IdHasher>>;
type FastSet<K> = HashSet<K, BuildHasherDefault<IdHasher>>;

#[derive(Clone, Debug, Serialize)]
pub struct Scenario {
    pub name: String,
    pub nodes: usize,
    pub width_m: f64,
    pub height_m: f64,
    pub range_m: f64,
    pub duration_s: u32,
    pub hotspots: usize,
    /// Share of waypoints drawn near a hotspot.
    pub hotspot_bias: f64,
    /// Seconds between texts, per person (mean).
    pub text_interval_s: f64,
    /// Seconds between photos, per person (mean); 0 = no photos.
    pub photo_interval_s: f64,
    pub text_ttl_s: f64,
    pub photo_ttl_s: f64,
    pub buffer_bytes: usize,
    /// Airtime per phone per second, bytes (shared by tx and rx).
    pub airtime_bytes_per_s: usize,
    pub hop_ms: f64,
    pub rounds: usize,
    pub low_battery_share: f64,
    pub gateway_share: f64,
    /// Stop generating traffic this many seconds before the end so every
    /// message has had its full lifetime.
    pub traffic_stop_before_end_s: u32,
}

impl Scenario {
    /// ~300 people on 1 km² over an hour: patchy connectivity, carry matters.
    pub fn festival() -> Self {
        Scenario {
            name: "festival".into(),
            nodes: 300,
            width_m: 1000.0,
            height_m: 1000.0,
            range_m: 30.0,
            duration_s: 3600,
            hotspots: 4,
            hotspot_bias: 0.7,
            text_interval_s: 300.0,
            photo_interval_s: 1800.0,
            text_ttl_s: 1800.0,
            photo_ttl_s: 1800.0,
            buffer_bytes: 4 * 1024 * 1024,
            airtime_bytes_per_s: 31_250, // 250 kbit/s, Bluetooth LE ballpark
            hop_ms: 50.0,
            rounds: 20,
            low_battery_share: 0.15,
            gateway_share: 0.0,
            traffic_stop_before_end_s: 1800,
        }
    }
    /// ~1,000 people packed into 300 m x 300 m for 30 minutes, small buffers.
    pub fn concert() -> Self {
        Scenario {
            name: "concert".into(),
            nodes: 1000,
            width_m: 300.0,
            height_m: 300.0,
            range_m: 20.0,
            duration_s: 1800,
            hotspots: 2,
            hotspot_bias: 0.8,
            text_interval_s: 300.0,
            photo_interval_s: 1200.0,
            text_ttl_s: 900.0,
            photo_ttl_s: 900.0,
            buffer_bytes: 2 * 1024 * 1024,
            airtime_bytes_per_s: 31_250,
            hop_ms: 50.0,
            rounds: 20,
            low_battery_share: 0.15,
            gateway_share: 0.0,
            traffic_stop_before_end_s: 900,
        }
    }
    /// 100 people over 4 km²: almost never a live path, pure store-carry-forward.
    pub fn sparse() -> Self {
        Scenario {
            name: "sparse".into(),
            nodes: 100,
            width_m: 2000.0,
            height_m: 2000.0,
            range_m: 40.0,
            duration_s: 7200,
            hotspots: 3,
            hotspot_bias: 0.5,
            text_interval_s: 600.0,
            photo_interval_s: 0.0,
            text_ttl_s: 3600.0,
            photo_ttl_s: 3600.0,
            buffer_bytes: 4 * 1024 * 1024,
            airtime_bytes_per_s: 31_250,
            hop_ms: 50.0,
            rounds: 20,
            low_battery_share: 0.15,
            gateway_share: 0.0,
            traffic_stop_before_end_s: 3600,
        }
    }
    /// Festival with 2 % of phones acting as opted-in HORIZON internet gateways.
    pub fn festival_gateways() -> Self {
        Scenario {
            name: "festival+gateways".into(),
            gateway_share: 0.02,
            ..Self::festival()
        }
    }
    /// Scale test: text only, many phones, short run.
    pub fn scale(nodes: usize) -> Self {
        let side = (nodes as f64 / 2500.0).sqrt() * 1000.0; // 2,500 phones per km²
        Scenario {
            name: format!("scale-{nodes}"),
            nodes,
            width_m: side,
            height_m: side,
            range_m: 20.0,
            duration_s: 600,
            hotspots: 6,
            hotspot_bias: 0.6,
            text_interval_s: 600.0,
            photo_interval_s: 0.0,
            text_ttl_s: 300.0,
            photo_ttl_s: 300.0,
            buffer_bytes: 1024 * 1024,
            airtime_bytes_per_s: 31_250,
            hop_ms: 50.0,
            rounds: 20,
            low_battery_share: 0.15,
            gateway_share: 0.0,
            traffic_stop_before_end_s: 300,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum PolicyKind {
    Flooding,
    SprayAndWait,
    Prophet,
    LeapHeuristic,
    LeapCost,
}

impl PolicyKind {
    pub const ALL: [PolicyKind; 5] = [
        PolicyKind::Flooding,
        PolicyKind::SprayAndWait,
        PolicyKind::Prophet,
        PolicyKind::LeapHeuristic,
        PolicyKind::LeapCost,
    ];
    pub fn build(self) -> Box<dyn RoutingPolicy<u32>> {
        match self {
            PolicyKind::Flooding => Box::new(Epidemic),
            PolicyKind::SprayAndWait => Box::new(SprayAndWait { copies: 8 }),
            PolicyKind::Prophet => Box::new(Prophet),
            PolicyKind::LeapHeuristic => Box::new(LeapAdaptive::default()),
            PolicyKind::LeapCost => Box::new(LeapCost::default()),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            PolicyKind::Flooding => "Flooding (epidemic)",
            PolicyKind::SprayAndWait => "Spray and Wait (L=8)",
            PolicyKind::Prophet => "PRoPHET",
            PolicyKind::LeapHeuristic => "LEAP heuristic",
            PolicyKind::LeapCost => "LEAP cost model J(a)",
        }
    }
    fn is_leap(self) -> bool {
        matches!(self, PolicyKind::LeapHeuristic | PolicyKind::LeapCost)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    Thumb(u32),
    Chunk(u32),
}

#[derive(Clone, Copy, Debug)]
struct Msg {
    src: u32,
    dst: u32,
    created: f64,
    expires: f64,
    size: u32,
    prio: Priority,
    kind: Kind,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    copies: u32,
    since: f64,
    own: bool,
}

struct Node {
    x: f64,
    y: f64,
    tx: f64,
    ty: f64,
    speed: f64,
    pause_until: f64,
    low_battery: bool,
    gateway: bool,
    buf: FastMap<u32, Held>,
    buf_bytes: usize,
    seen: FastSet<u32>,
    acks: FastSet<u32>,
    prophet: Predictability<u32>,
    neighbors: Vec<u32>,
    budget: f64,
}

/// Messages and acks one side still has to offer the other during a contact.
#[derive(Default)]
struct Offer {
    msgs: [VecDeque<u32>; 5],
    acks: VecDeque<u32>,
}

struct Traffic {
    msgs: Vec<Msg>,
    /// (time, msg index) sorted by time.
    schedule: Vec<(f64, u32)>,
    photos: u32,
}

fn gen_traffic(sc: &Scenario, rng: &mut ChaCha8Rng) -> Traffic {
    let n = sc.nodes as u32;
    let group = |i: u32| i / 5;
    let friend = |rng: &mut ChaCha8Rng, i: u32| loop {
        let g = group(i) * 5;
        let f = g + rng.gen_range(0..5);
        if f != i && f < n {
            break f;
        }
        if n < 2 {
            break i;
        }
        let r = rng.gen_range(0..n);
        if r != i {
            break r;
        }
    };
    let horizon = (sc.duration_s.saturating_sub(sc.traffic_stop_before_end_s)) as f64;
    let mut msgs = Vec::new();
    let mut schedule = Vec::new();
    let mut photos = 0;
    let exp = |rng: &mut ChaCha8Rng, mean: f64| -mean * (1.0 - rng.gen::<f64>()).ln();
    for i in 0..n {
        let mut t = exp(rng, sc.text_interval_s);
        while t < horizon {
            let dst = friend(rng, i);
            schedule.push((t, msgs.len() as u32));
            msgs.push(Msg {
                src: i,
                dst,
                created: t,
                expires: t + sc.text_ttl_s,
                size: 1024,
                prio: Priority::High,
                kind: Kind::Text,
            });
            t += exp(rng, sc.text_interval_s);
        }
        if sc.photo_interval_s > 0.0 {
            let mut t = exp(rng, sc.photo_interval_s);
            while t < horizon {
                let dst = friend(rng, i);
                let pid = photos;
                photos += 1;
                for c in 0..8u32 {
                    let (size, prio, kind) = if c == 0 {
                        (20 * 1024, Priority::Normal, Kind::Thumb(pid))
                    } else {
                        (32 * 1024, Priority::Background, Kind::Chunk(pid))
                    };
                    schedule.push((t, msgs.len() as u32));
                    msgs.push(Msg {
                        src: i,
                        dst,
                        created: t,
                        expires: t + sc.photo_ttl_s,
                        size,
                        prio,
                        kind,
                    });
                }
                t += exp(rng, sc.photo_interval_s);
            }
        }
    }
    schedule.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    Traffic {
        msgs,
        schedule,
        photos,
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Metrics {
    pub policy: String,
    pub seed: u64,
    pub texts: usize,
    pub text_delivery_ratio: f64,
    pub text_latency_median_s: f64,
    pub text_latency_p95_s: f64,
    /// Share of delivered texts that arrived in under one second.
    pub text_under_1s_share: f64,
    /// Share of all texts whose recipient had a live multi-hop path (at most
    /// `rounds` hops) from the sender at the moment of sending: the ceiling for
    /// sub-second delivery under any routing.
    pub text_live_path_share: f64,
    /// Share of those live-path texts delivered in under one second.
    pub live_path_texts_under_1s: f64,
    pub photos: usize,
    pub photo_preview_ratio: f64,
    pub photo_preview_median_s: f64,
    pub photo_complete_ratio: f64,
    pub data_transmissions: u64,
    pub data_bytes: u64,
    pub control_bytes: u64,
    pub transmissions_per_delivered: f64,
    pub bytes_per_delivered: f64,
    pub buffer_drops: u64,
    pub redundant_arrivals_at_recipient: u64,
    /// Shown twice to a user: always 0 because recipients deduplicate by id.
    pub duplicates_displayed: u64,
    pub low_battery_relay_bytes: u64,
    pub runtime_ms: u128,
}

struct Pctl(Vec<f64>);
impl Pctl {
    fn q(&mut self, q: f64) -> f64 {
        if self.0.is_empty() {
            return f64::NAN;
        }
        self.0.sort_by(|a, b| a.total_cmp(b));
        let i = ((self.0.len() - 1) as f64 * q).round() as usize;
        self.0[i]
    }
}

struct Util<'a> {
    me: &'a Predictability<u32>,
    peer: &'a Predictability<u32>,
}
impl Utility<u32> for Util<'_> {
    fn mine(&self, d: &u32) -> f64 {
        self.me.get(d)
    }
    fn peers(&self, d: &u32) -> f64 {
        self.peer.get(d)
    }
}

const SUMMARY_BYTES_PER_MSG: u64 = 16;
const PROPHET_BYTES_PER_ENTRY: u64 = 20;
const ACK_BYTES: u64 = 40;
const AIRTIME_BURST: f64 = 64.0 * 1024.0;
/// LEAP live-path discovery: a route request is rebroadcast once by every
/// phone it reaches, and the reply travels back along the path.
const RREQ_BYTES: u64 = 32;
const RREP_BYTES: u64 = 32;
/// The sender retries discovery for an undelivered text this often.
const DISCOVERY_RETRY_S: f64 = 5.0;

pub fn run(sc: &Scenario, kind: PolicyKind, seed: u64) -> Metrics {
    let started = std::time::Instant::now();
    let policy = kind.build();
    let uses_acks = policy.uses_acks();
    let prio_sched = policy.priority_scheduling();
    let uses_prophet = policy.uses_predictability();
    let buffer_policy = policy.buffer_policy();
    let leap = kind.is_leap();

    // Identical mobility and traffic for every policy with this seed.
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let hotspots: Vec<(f64, f64)> = (0..sc.hotspots.max(1))
        .map(|_| {
            (
                rng.gen_range(0.15..0.85) * sc.width_m,
                rng.gen_range(0.15..0.85) * sc.height_m,
            )
        })
        .collect();
    let traffic = gen_traffic(sc, &mut rng);
    let mut mob = ChaCha8Rng::seed_from_u64(seed ^ 0x5EED);
    let waypoint = |mob: &mut ChaCha8Rng| -> (f64, f64) {
        if mob.gen::<f64>() < sc.hotspot_bias {
            let (hx, hy) = hotspots[mob.gen_range(0..hotspots.len())];
            let r = 40.0 * (-2.0 * (1.0 - mob.gen::<f64>()).ln()).sqrt();
            let a = mob.gen::<f64>() * std::f64::consts::TAU;
            (
                (hx + r * a.cos()).clamp(0.0, sc.width_m),
                (hy + r * a.sin()).clamp(0.0, sc.height_m),
            )
        } else {
            (
                mob.gen::<f64>() * sc.width_m,
                mob.gen::<f64>() * sc.height_m,
            )
        }
    };
    let params = ProphetParams::default();
    let mut nodes: Vec<Node> = (0..sc.nodes)
        .map(|i| {
            let (x, y) = waypoint(&mut mob);
            let (tx, ty) = waypoint(&mut mob);
            Node {
                x,
                y,
                tx,
                ty,
                speed: mob.gen_range(0.5..1.5),
                pause_until: 0.0,
                low_battery: (i as f64) < sc.low_battery_share * sc.nodes as f64 || false,
                gateway: false,
                buf: FastMap::default(),
                buf_bytes: 0,
                seen: FastSet::default(),
                acks: FastSet::default(),
                prophet: Predictability::new(params),
                neighbors: Vec::new(),
                budget: 0.0,
            }
        })
        .collect();
    // Spread the low-battery and gateway roles across friend groups.
    let mut role_rng = ChaCha8Rng::seed_from_u64(seed ^ 0xBA77);
    for n in nodes.iter_mut() {
        n.low_battery = role_rng.gen::<f64>() < sc.low_battery_share;
        n.gateway = role_rng.gen::<f64>() < sc.gateway_share;
    }

    let msgs = &traffic.msgs;
    let mut delivered_at: Vec<f64> = vec![f64::NAN; msgs.len()];
    let mut contacts: FastMap<u64, (Offer, Offer)> = FastMap::default();
    let mut m = Metrics {
        policy: kind.label().into(),
        seed,
        ..Default::default()
    };
    let mut next_traffic = 0usize;
    let mut live: FastSet<u32> = FastSet::default();
    // LEAP live-path routing: active source routes and next discovery times.
    let mut routes: FastMap<u32, (Vec<u32>, usize)> = FastMap::default();
    let mut discovery: Vec<(u32, f64)> = Vec::new();
    let cell = sc.range_m.max(1.0);
    let gw = sc.width_m / cell;
    let key = |a: u32, b: u32| ((a.min(b) as u64) << 32) | a.max(b) as u64;

    for step in 0..sc.duration_s {
        let now = step as f64;

        // 1. Move.
        for n in nodes.iter_mut() {
            if now < n.pause_until {
                continue;
            }
            let (dx, dy) = (n.tx - n.x, n.ty - n.y);
            let d = (dx * dx + dy * dy).sqrt();
            if d <= n.speed {
                n.x = n.tx;
                n.y = n.ty;
                n.pause_until = now + mob.gen_range(0.0..60.0);
                let (tx, ty) = waypoint(&mut mob);
                n.tx = tx;
                n.ty = ty;
                n.speed = mob.gen_range(0.5..1.5);
            } else {
                n.x += dx / d * n.speed;
                n.y += dy / d * n.speed;
            }
        }

        // 2. Neighbours via a grid.
        let mut grid: FastMap<u64, Vec<u32>> = FastMap::default();
        for (i, n) in nodes.iter().enumerate() {
            let c = ((n.y / cell) as u64) * (gw as u64 + 1) + (n.x / cell) as u64;
            grid.entry(c).or_default().push(i as u32);
        }
        let mut new_nbrs: Vec<Vec<u32>> = vec![Vec::new(); nodes.len()];
        let r2 = sc.range_m * sc.range_m;
        for (i, n) in nodes.iter().enumerate() {
            let (cx, cy) = ((n.x / cell) as i64, (n.y / cell) as i64);
            for oy in -1..=1 {
                for ox in -1..=1 {
                    let (x, y) = (cx + ox, cy + oy);
                    if x < 0 || y < 0 {
                        continue;
                    }
                    let c = (y as u64) * (gw as u64 + 1) + x as u64;
                    if let Some(v) = grid.get(&c) {
                        for &j in v {
                            if j as usize != i {
                                let o = &nodes[j as usize];
                                if (o.x - n.x).powi(2) + (o.y - n.y).powi(2) <= r2 {
                                    new_nbrs[i].push(j);
                                }
                            }
                        }
                    }
                }
            }
        }

        // 3. Contacts that ended / began.
        let mut started: Vec<(u32, u32)> = Vec::new();
        for (i, nb) in new_nbrs.iter().enumerate() {
            for &j in nb {
                if (i as u32) < j && !nodes[i].neighbors.contains(&j) {
                    started.push((i as u32, j));
                }
            }
        }
        for (i, n) in nodes.iter_mut().enumerate() {
            for &j in &n.neighbors {
                if (i as u32) < j && !new_nbrs[i].contains(&j) {
                    contacts.remove(&key(i as u32, j));
                }
            }
            n.neighbors = std::mem::take(&mut new_nbrs[i]);
            // Airtime accrues as a token bucket so a 32 KB chunk can go out
            // over a couple of seconds; capped so idle time cannot be hoarded.
            n.budget = (n.budget
                + sc.airtime_bytes_per_s as f64 / (1.0 + n.neighbors.len() as f64 / 8.0))
                .min(AIRTIME_BURST);
        }

        // 4. Expire.
        for n in nodes.iter_mut() {
            let mut freed = 0;
            n.buf.retain(|id, _| {
                let keep = msgs[*id as usize].expires > now;
                if !keep {
                    freed += msgs[*id as usize].size as usize;
                }
                keep
            });
            n.buf_bytes -= freed;
        }

        // 5. New messages.
        while next_traffic < traffic.schedule.len() && traffic.schedule[next_traffic].0 <= now {
            let id = traffic.schedule[next_traffic].1;
            next_traffic += 1;
            let msg = msgs[id as usize];
            let src = msg.src as usize;
            if msg.kind == Kind::Text && live_path(&nodes, msg.src, msg.dst, sc.rounds) {
                live.insert(id);
            }
            let copies = policy.initial_copies(msg.prio, nodes[src].neighbors.len());
            nodes[src].seen.insert(id);
            if leap && msg.kind == Kind::Text {
                discovery.push((id, now));
            }
            if store(
                &mut nodes[src],
                msgs,
                id,
                Held {
                    copies,
                    since: now,
                    own: true,
                },
                sc.buffer_bytes,
                buffer_policy,
                &mut m,
            ) {
                offer_to_contacts(&nodes, &mut contacts, src as u32, id, prio_sched, msgs, key);
            }
        }

        // 6. New contacts: summary exchange, PRoPHET update, offers.
        for &(a, b) in &started {
            let (ua, ub) = (a as usize, b as usize);
            m.control_bytes +=
                SUMMARY_BYTES_PER_MSG * (nodes[ua].buf.len() + nodes[ub].buf.len()) as u64;
            if uses_prophet {
                let t_ms = (now * 1000.0) as u64;
                nodes[ua].prophet.on_encounter(b, t_ms);
                nodes[ub].prophet.on_encounter(a, t_ms);
                let ta = nodes[ua].prophet.top(params.transitive_top);
                let tb = nodes[ub].prophet.top(params.transitive_top);
                nodes[ua].prophet.transitive(b, &tb, a);
                nodes[ub].prophet.transitive(a, &ta, b);
                m.control_bytes += PROPHET_BYTES_PER_ENTRY * (ta.len() + tb.len()) as u64;
            }
            let mk = |from: &Node, to: &Node| {
                let mut o = Offer::default();
                let mut ids: Vec<(u32, f64)> = from
                    .buf
                    .iter()
                    .filter(|(id, _)| !to.seen.contains(id))
                    .map(|(id, h)| (*id, h.since))
                    .collect();
                ids.sort_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
                for (id, _) in ids {
                    let lane = if prio_sched {
                        msgs[id as usize].prio.index()
                    } else {
                        0
                    };
                    o.msgs[lane].push_back(id);
                }
                if uses_acks {
                    let mut acks: Vec<u32> = from
                        .acks
                        .iter()
                        .filter(|x| !to.acks.contains(x))
                        .copied()
                        .collect();
                    acks.sort_unstable();
                    o.acks.extend(acks);
                }
                o
            };
            let pair = (mk(&nodes[ua], &nodes[ub]), mk(&nodes[ub], &nodes[ua]));
            contacts.insert(key(a, b), pair);
        }

        // 7. HORIZON: recipients next to a gateway collect from the internet mailbox.
        //    (Handled inside transfer: a gateway that holds a copy counts as a
        //    live path to every recipient within range of any gateway.)
        let gateway_reach: FastSet<u32> = if sc.gateway_share > 0.0 && leap {
            nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| {
                    n.gateway || n.neighbors.iter().any(|j| nodes[*j as usize].gateway)
                })
                .map(|(i, _)| i as u32)
                .collect()
        } else {
            FastSet::default()
        };
        if !gateway_reach.is_empty() {
            // Any gateway's held messages to a reachable recipient are delivered.
            let mut deliveries = Vec::new();
            for (gi, g) in nodes.iter().enumerate() {
                if !g.gateway {
                    continue;
                }
                for id in g.buf.keys() {
                    let d = msgs[*id as usize].dst;
                    if gateway_reach.contains(&d) && !nodes[d as usize].seen.contains(id) {
                        deliveries.push((gi, *id, d));
                    }
                }
            }
            for (_, id, d) in deliveries {
                if nodes[d as usize].seen.contains(&id) {
                    continue;
                }
                m.data_transmissions += 2; // up to the mailbox and down again
                m.data_bytes += 2 * msgs[id as usize].size as u64;
                deliver(
                    &mut nodes,
                    &mut delivered_at,
                    &mut contacts,
                    msgs,
                    id,
                    d,
                    now + 0.5,
                    uses_acks,
                    key,
                );
            }
        }

        // 7b. LEAP live-path discovery for undelivered texts (AODV-style
        //     expanding search; the route is used as a fast lane while the
        //     store-carry-forward copies remain as the fallback).
        if leap {
            let mut keep = Vec::with_capacity(discovery.len());
            for &(id, at) in &discovery {
                let msg = msgs[id as usize];
                if !delivered_at[id as usize].is_nan()
                    || msg.expires <= now
                    || (uses_acks && nodes[msg.src as usize].acks.contains(&id))
                {
                    continue;
                }
                if at > now || routes.contains_key(&id) {
                    keep.push((id, at));
                    continue;
                }
                let (path, visited) = shortest_path(&nodes, msg.src, msg.dst, sc.rounds);
                m.control_bytes += RREQ_BYTES * visited as u64;
                if let Some(p) = path {
                    m.control_bytes += RREP_BYTES * p.len() as u64;
                    routes.insert(id, (p, 0));
                }
                keep.push((id, now + DISCOVERY_RETRY_S));
            }
            discovery = keep;
        }

        // 8. Transfers, several rounds per second for fast multi-hop.
        let mut pairs: Vec<u64> = contacts.keys().copied().collect();
        pairs.sort_unstable();
        for round in 0..sc.rounds {
            let t = now + round as f64 * sc.hop_ms / 1000.0;
            let mut moved = false;
            // Routed texts advance one hop per round, ahead of everything else.
            let mut ids: Vec<u32> = routes.keys().copied().collect();
            ids.sort_unstable();
            for id in ids {
                let (path, pos) = routes.get(&id).cloned().unwrap();
                let (u, v) = (path[pos], path[pos + 1]);
                let (ui, vi) = (u as usize, v as usize);
                let msg = msgs[id as usize];
                let size = msg.size as f64;
                if !nodes[ui].neighbors.contains(&v)
                    || !nodes[ui].seen.contains(&id)
                    || msg.expires <= t
                {
                    routes.remove(&id); // path broke: the carried copies take over
                    continue;
                }
                if nodes[ui].budget < size || nodes[vi].budget < size {
                    continue; // wait for airtime
                }
                moved = true;
                if !nodes[vi].seen.contains(&id) {
                    nodes[ui].budget -= size;
                    nodes[vi].budget -= size;
                    m.data_transmissions += 1;
                    m.data_bytes += msg.size as u64;
                    if v == msg.dst {
                        deliver(
                            &mut nodes,
                            &mut delivered_at,
                            &mut contacts,
                            msgs,
                            id,
                            v,
                            t + sc.hop_ms / 1000.0,
                            uses_acks,
                            key,
                        );
                        routes.remove(&id);
                        continue;
                    }
                    if nodes[vi].low_battery {
                        m.low_battery_relay_bytes += msg.size as u64;
                    }
                    nodes[vi].seen.insert(id);
                    if store(
                        &mut nodes[vi],
                        msgs,
                        id,
                        Held {
                            copies: 1,
                            since: t,
                            own: false,
                        },
                        sc.buffer_bytes,
                        buffer_policy,
                        &mut m,
                    ) {
                        offer_to_contacts(&nodes, &mut contacts, v, id, true, msgs, key);
                    }
                } else if v == msg.dst {
                    routes.remove(&id);
                    continue;
                }
                routes.get_mut(&id).unwrap().1 += 1;
            }
            for &k in &pairs {
                let (a, b) = ((k >> 32) as u32, k as u32);
                for (u, v) in [(a, b), (b, a)] {
                    moved |= transfer(
                        sc,
                        &*policy,
                        kind,
                        &mut nodes,
                        &mut contacts,
                        &mut delivered_at,
                        msgs,
                        &mut m,
                        u,
                        v,
                        t,
                        k,
                        uses_acks,
                        prio_sched,
                        buffer_policy,
                        &gateway_reach,
                        key,
                    );
                }
            }
            if !moved {
                break;
            }
        }
    }

    // Metrics.
    let mut lat = Pctl(Vec::new());
    let (mut texts, mut text_ok, mut fast) = (0usize, 0usize, 0usize);
    let mut photo_parts: FastMap<u32, (bool, f64, u32, f64)> = FastMap::default();
    for (i, msg) in msgs.iter().enumerate() {
        let d = delivered_at[i];
        match msg.kind {
            Kind::Text => {
                texts += 1;
                if !d.is_nan() {
                    text_ok += 1;
                    lat.0.push(d - msg.created);
                    if d - msg.created < 1.0 {
                        fast += 1;
                    }
                }
            }
            Kind::Thumb(p) => {
                let e = photo_parts
                    .entry(p)
                    .or_insert((false, f64::NAN, 0, msg.created));
                if !d.is_nan() {
                    e.0 = true;
                    e.1 = d - msg.created;
                    e.2 += 1;
                }
            }
            Kind::Chunk(p) => {
                let e = photo_parts
                    .entry(p)
                    .or_insert((false, f64::NAN, 0, msg.created));
                if !d.is_nan() {
                    e.2 += 1;
                }
            }
        }
    }
    m.texts = texts;
    m.text_live_path_share = live.len() as f64 / texts.max(1) as f64;
    m.live_path_texts_under_1s = live
        .iter()
        .filter(|id| delivered_at[**id as usize] - msgs[**id as usize].created < 1.0)
        .count() as f64
        / live.len().max(1) as f64;
    m.text_delivery_ratio = text_ok as f64 / texts.max(1) as f64;
    m.text_latency_median_s = lat.q(0.5);
    m.text_latency_p95_s = lat.q(0.95);
    m.text_under_1s_share = fast as f64 / text_ok.max(1) as f64;
    m.photos = traffic.photos as usize;
    if m.photos > 0 {
        let mut pv = Pctl(photo_parts.values().filter(|p| p.0).map(|p| p.1).collect());
        m.photo_preview_ratio =
            photo_parts.values().filter(|p| p.0).count() as f64 / m.photos as f64;
        m.photo_preview_median_s = pv.q(0.5);
        m.photo_complete_ratio =
            photo_parts.values().filter(|p| p.2 == 8).count() as f64 / m.photos as f64;
    }
    let delivered = delivered_at.iter().filter(|d| !d.is_nan()).count().max(1) as f64;
    m.transmissions_per_delivered = m.data_transmissions as f64 / delivered;
    m.bytes_per_delivered = (m.data_bytes + m.control_bytes) as f64 / delivered;
    m.runtime_ms = started.elapsed().as_millis();
    m
}

/// Breadth-first search over live links (what a route request flood finds).
/// Returns the path src..=dst and how many phones the request reached.
fn shortest_path(nodes: &[Node], src: u32, dst: u32, max_hops: usize) -> (Option<Vec<u32>>, usize) {
    let mut parent: FastMap<u32, u32> = FastMap::default();
    parent.insert(src, src);
    let mut frontier = vec![src];
    for _ in 0..max_hops {
        let mut next = Vec::new();
        for u in frontier {
            for &v in &nodes[u as usize].neighbors {
                if parent.contains_key(&v) {
                    continue;
                }
                parent.insert(v, u);
                if v == dst {
                    let mut path = vec![dst];
                    let mut x = dst;
                    while x != src {
                        x = parent[&x];
                        path.push(x);
                    }
                    path.reverse();
                    return (Some(path), parent.len());
                }
                next.push(v);
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    (None, parent.len())
}

fn live_path(nodes: &[Node], src: u32, dst: u32, max_hops: usize) -> bool {
    let mut seen: FastSet<u32> = FastSet::default();
    let mut frontier = vec![src];
    seen.insert(src);
    for _ in 0..max_hops {
        let mut next = Vec::new();
        for u in frontier {
            for &v in &nodes[u as usize].neighbors {
                if v == dst {
                    return true;
                }
                if seen.insert(v) {
                    next.push(v);
                }
            }
        }
        if next.is_empty() {
            return false;
        }
        frontier = next;
    }
    false
}

fn offer_to_contacts(
    nodes: &[Node],
    contacts: &mut FastMap<u64, (Offer, Offer)>,
    holder: u32,
    id: u32,
    prio_sched: bool,
    msgs: &[Msg],
    key: impl Fn(u32, u32) -> u64,
) {
    let lane = if prio_sched {
        msgs[id as usize].prio.index()
    } else {
        0
    };
    for &j in &nodes[holder as usize].neighbors {
        if let Some((ab, ba)) = contacts.get_mut(&key(holder, j)) {
            let o = if holder < j { ab } else { ba };
            o.msgs[lane].push_back(id);
        }
    }
}

fn offer_ack(
    nodes: &[Node],
    contacts: &mut FastMap<u64, (Offer, Offer)>,
    holder: u32,
    id: u32,
    key: impl Fn(u32, u32) -> u64,
) {
    for &j in &nodes[holder as usize].neighbors {
        if let Some((ab, ba)) = contacts.get_mut(&key(holder, j)) {
            let o = if holder < j { ab } else { ba };
            o.acks.push_back(id);
        }
    }
}

/// Put a message in a buffer, evicting per policy. Returns false if it did not fit.
fn store(
    n: &mut Node,
    msgs: &[Msg],
    id: u32,
    h: Held,
    cap: usize,
    bp: BufferPolicy,
    m: &mut Metrics,
) -> bool {
    let size = msgs[id as usize].size as usize;
    while n.buf_bytes + size > cap {
        let victim = match bp {
            BufferPolicy::DropOldest => n
                .buf
                .iter()
                .min_by(|a, b| a.1.since.total_cmp(&b.1.since).then(a.0.cmp(b.0)))
                .map(|(i, _)| *i),
            BufferPolicy::LeapUtility => n
                .buf
                .iter()
                .filter(|(i, x)| {
                    !x.own && msgs[**i as usize].prio.index() >= msgs[id as usize].prio.index()
                })
                .max_by(|a, b| {
                    let (pa, pb) = (
                        msgs[*a.0 as usize].prio.index(),
                        msgs[*b.0 as usize].prio.index(),
                    );
                    pa.cmp(&pb)
                        .then(a.1.copies.cmp(&b.1.copies))
                        .then(b.1.since.total_cmp(&a.1.since))
                        .then(a.0.cmp(b.0))
                })
                .map(|(i, _)| *i),
        };
        match victim {
            Some(v) => {
                n.buf.remove(&v);
                n.buf_bytes -= msgs[v as usize].size as usize;
                m.buffer_drops += 1;
            }
            None => {
                m.buffer_drops += 1;
                return false;
            }
        }
    }
    n.buf_bytes += size;
    n.buf.insert(id, h);
    true
}

#[allow(clippy::too_many_arguments)]
fn deliver(
    nodes: &mut [Node],
    delivered_at: &mut [f64],
    contacts: &mut FastMap<u64, (Offer, Offer)>,
    _msgs: &[Msg],
    id: u32,
    dst: u32,
    t: f64,
    uses_acks: bool,
    key: impl Fn(u32, u32) -> u64 + Copy,
) {
    nodes[dst as usize].seen.insert(id);
    if delivered_at[id as usize].is_nan() {
        delivered_at[id as usize] = t;
    }
    if uses_acks && nodes[dst as usize].acks.insert(id) {
        offer_ack(nodes, contacts, dst, id, key);
    }
}

#[allow(clippy::too_many_arguments)]
fn transfer(
    sc: &Scenario,
    policy: &dyn RoutingPolicy<u32>,
    kind: PolicyKind,
    nodes: &mut [Node],
    contacts: &mut FastMap<u64, (Offer, Offer)>,
    delivered_at: &mut [f64],
    msgs: &[Msg],
    m: &mut Metrics,
    u: u32,
    v: u32,
    t: f64,
    k: u64,
    uses_acks: bool,
    _prio_sched: bool,
    bp: BufferPolicy,
    gateway_reach: &FastSet<u32>,
    key: impl Fn(u32, u32) -> u64 + Copy,
) -> bool {
    let (ui, vi) = (u as usize, v as usize);
    let mut moved = false;

    // Acks first (Control lane).
    loop {
        let Some((ab, ba)) = contacts.get_mut(&k) else {
            return moved;
        };
        let o = if u < v { ab } else { ba };
        let Some(&id) = o.acks.front() else { break };
        if nodes[ui].budget < ACK_BYTES as f64 || nodes[vi].budget < ACK_BYTES as f64 {
            return moved;
        }
        o.acks.pop_front();
        if nodes[vi].acks.contains(&id) {
            continue;
        }
        nodes[ui].budget -= ACK_BYTES as f64;
        nodes[vi].budget -= ACK_BYTES as f64;
        m.control_bytes += ACK_BYTES;
        moved = true;
        nodes[vi].acks.insert(id);
        nodes[vi].seen.insert(id);
        if let Some(h) = nodes[vi].buf.remove(&id) {
            let _ = h;
            nodes[vi].buf_bytes -= msgs[id as usize].size as usize;
        }
        offer_ack(nodes, contacts, v, id, key);
    }

    let crowd = CrowdLevel::from_neighbors(nodes[ui].neighbors.len());
    let congestion = match crowd {
        CrowdLevel::Sparse => 0.0,
        CrowdLevel::Normal => 0.2,
        CrowdLevel::Crowded => 0.6,
        CrowdLevel::Extreme => 0.9,
    };
    let link = LinkEstimate {
        throughput_bps: sc.airtime_bytes_per_s as f64 * 8.0,
        // Two people walking ~1 m/s relative cross a 2r disc in about 2r seconds.
        expected_contact_ms: 2.0 * sc.range_m * 1000.0,
        queue_bytes_ahead: 0,
        energy_j_per_mb: 2.0,
        battery: if nodes[ui].low_battery { 0.1 } else { 1.0 },
        congestion,
    };
    let peer_may_relay = !(kind.is_leap() && nodes[vi].low_battery);

    for lane in 0..5 {
        loop {
            let Some((ab, ba)) = contacts.get_mut(&k) else {
                return moved;
            };
            let o = if u < v { ab } else { ba };
            let Some(&id) = o.msgs[lane].front() else {
                break;
            };
            let msg = msgs[id as usize];
            let Some(h) = nodes[ui].buf.get(&id).copied() else {
                o.msgs[lane].pop_front();
                continue;
            };
            if nodes[vi].seen.contains(&id)
                || (uses_acks && nodes[vi].acks.contains(&id))
                || msg.expires <= t
            {
                o.msgs[lane].pop_front();
                continue;
            }
            let size = msg.size as f64;
            if nodes[ui].budget < size || nodes[vi].budget < size {
                return moved; // out of airtime this round; keep the queue
            }
            let mv = MsgView {
                dst: msg.dst,
                priority: msg.prio,
                copies: h.copies,
                size_bytes: msg.size,
                ttl_left_ms: ((msg.expires - t) * 1000.0) as u64,
            };
            let to_dst_live = nodes[vi].neighbors.contains(&msg.dst)
                || (nodes[vi].gateway && gateway_reach.contains(&msg.dst));
            let pv = PeerView {
                id: v,
                may_relay: peer_may_relay,
                connected_to_dst: to_dst_live,
                link,
            };
            let util = Util {
                me: &nodes[ui].prophet,
                peer: &nodes[vi].prophet,
            };
            let d = policy.decide(&mv, &pv, &util);
            o.msgs[lane].pop_front();
            if d == Decision::Skip {
                continue;
            }
            nodes[ui].budget -= size;
            nodes[vi].budget -= size;
            m.data_transmissions += 1;
            m.data_bytes += msg.size as u64;
            moved = true;
            if nodes[vi].low_battery && v != msg.dst {
                m.low_battery_relay_bytes += msg.size as u64;
            }
            if v == msg.dst {
                if nodes[vi].seen.contains(&id) {
                    m.redundant_arrivals_at_recipient += 1;
                } else {
                    deliver(
                        nodes,
                        delivered_at,
                        contacts,
                        msgs,
                        id,
                        v,
                        t + sc.hop_ms / 1000.0,
                        uses_acks,
                        key,
                    );
                }
                if !h.own {
                    nodes[ui].buf.remove(&id);
                    nodes[ui].buf_bytes -= msg.size as usize;
                }
                continue;
            }
            let (give, keep) = match d {
                Decision::Replicate { give, keep, .. } => (give, keep),
                Decision::Handoff => (h.copies, 0),
                _ => continue,
            };
            nodes[vi].seen.insert(id);
            let stored = store(
                &mut nodes[vi],
                msgs,
                id,
                Held {
                    copies: give,
                    since: t,
                    own: false,
                },
                sc.buffer_bytes,
                bp,
                m,
            );
            if stored {
                offer_to_contacts(nodes, contacts, v, id, true, msgs, key);
                if keep == 0 {
                    nodes[ui].buf.remove(&id);
                    nodes[ui].buf_bytes -= msg.size as usize;
                } else if let Some(x) = nodes[ui].buf.get_mut(&id) {
                    x.copies = keep;
                }
            }
        }
    }
    moved
}

/// Mean and spread across seeds for one policy in one scenario.
#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub scenario: String,
    pub policy: String,
    pub seeds: usize,
    pub text_delivery_ratio: (f64, f64),
    pub text_latency_median_s: (f64, f64),
    pub text_latency_p95_s: (f64, f64),
    pub text_under_1s_share: (f64, f64),
    pub text_live_path_share: (f64, f64),
    pub live_path_texts_under_1s: (f64, f64),
    pub photo_preview_ratio: (f64, f64),
    pub photo_preview_median_s: (f64, f64),
    pub photo_complete_ratio: (f64, f64),
    pub transmissions_per_delivered: (f64, f64),
    pub bytes_per_delivered: (f64, f64),
    pub buffer_drops: (f64, f64),
    pub low_battery_relay_bytes: (f64, f64),
    pub duplicates_displayed: u64,
    pub runs: Vec<Metrics>,
}

fn mean_sd(v: &[f64]) -> (f64, f64) {
    let v: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return (f64::NAN, f64::NAN);
    }
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let sd = if v.len() > 1 {
        (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
    } else {
        0.0
    };
    (mean, sd)
}

pub fn summarize(scenario: &str, runs: Vec<Metrics>) -> Summary {
    let f = |g: fn(&Metrics) -> f64| mean_sd(&runs.iter().map(g).collect::<Vec<_>>());
    Summary {
        scenario: scenario.into(),
        policy: runs[0].policy.clone(),
        seeds: runs.len(),
        text_delivery_ratio: f(|m| m.text_delivery_ratio),
        text_latency_median_s: f(|m| m.text_latency_median_s),
        text_latency_p95_s: f(|m| m.text_latency_p95_s),
        text_under_1s_share: f(|m| m.text_under_1s_share),
        text_live_path_share: f(|m| m.text_live_path_share),
        live_path_texts_under_1s: f(|m| m.live_path_texts_under_1s),
        photo_preview_ratio: f(|m| m.photo_preview_ratio),
        photo_preview_median_s: f(|m| m.photo_preview_median_s),
        photo_complete_ratio: f(|m| m.photo_complete_ratio),
        transmissions_per_delivered: f(|m| m.transmissions_per_delivered),
        bytes_per_delivered: f(|m| m.bytes_per_delivered),
        buffer_drops: f(|m| m.buffer_drops as f64),
        low_battery_relay_bytes: f(|m| m.low_battery_relay_bytes as f64),
        duplicates_displayed: runs.iter().map(|m| m.duplicates_displayed).sum(),
        runs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Scenario {
        Scenario {
            name: "tiny".into(),
            nodes: 40,
            width_m: 200.0,
            height_m: 200.0,
            duration_s: 600,
            text_interval_s: 60.0,
            photo_interval_s: 300.0,
            text_ttl_s: 300.0,
            photo_ttl_s: 300.0,
            traffic_stop_before_end_s: 300,
            ..Scenario::festival()
        }
    }

    #[test]
    fn deterministic_per_seed() {
        let a = run(&tiny(), PolicyKind::LeapCost, 3);
        let b = run(&tiny(), PolicyKind::LeapCost, 3);
        assert_eq!(a.text_delivery_ratio, b.text_delivery_ratio);
        assert_eq!(a.data_bytes, b.data_bytes);
    }

    #[test]
    fn same_traffic_for_every_policy() {
        let sc = tiny();
        let counts: Vec<usize> = PolicyKind::ALL
            .iter()
            .map(|k| run(&sc, *k, 1).texts)
            .collect();
        assert!(counts.windows(2).all(|w| w[0] == w[1]));
        assert!(counts[0] > 50);
    }

    #[test]
    fn sanity_flooding_delivers_most_spray_sends_least() {
        let sc = tiny();
        let flood = run(&sc, PolicyKind::Flooding, 2);
        let snw = run(&sc, PolicyKind::SprayAndWait, 2);
        assert!(
            flood.text_delivery_ratio > 0.3,
            "{:?}",
            flood.text_delivery_ratio
        );
        assert!(snw.transmissions_per_delivered < flood.transmissions_per_delivered);
        assert_eq!(flood.duplicates_displayed, 0);
    }
}
