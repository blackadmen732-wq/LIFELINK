//! "The Unbroken Image": a photo crosses an offline relay chain, one link is
//! cut halfway through, and the recipient still rebuilds a bit-identical file.
//!
//! What runs for real here: Ed25519/X25519 identities, AEGIS end-to-end
//! encryption, PRISM Continuity Reed-Solomon blocks, block-inventory exchange,
//! the VELOCITY contact budget and SHA-256 checks. What is modelled: the radio.
//! Contacts are function calls with a byte budget and a random loss rate, so this
//! shows the data path, not phone-to-phone timing.
//!
//! Usage: unbroken-image [PHOTO] [--out DIR] [--loss 0.08] [--seed 7]

use std::collections::BTreeMap;
use std::path::PathBuf;

use leap_identity::Identity;
use leap_media::continuity::{
    self, Block, BlockAccepted, ContinuityParams, ObjectHeader, Reconstructor,
};
use leap_velocity::{
    contact::{RESERVED_MS, SAFETY_FACTOR},
    safe_budget_bytes,
};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

/// A relay's store: just blocks keyed by (stripe, index). Relays never see the
/// photo, only encrypted blocks.
#[derive(Default)]
struct Carrier {
    name: &'static str,
    blocks: BTreeMap<(u32, u32), Block>,
}

struct Air {
    rng: ChaCha8Rng,
    loss: f64,
    bytes: u64,
    sent: u64,
    lost: u64,
}

impl Air {
    /// One radio transfer; returns false if the block was lost in the air.
    fn send(&mut self, b: &Block) -> bool {
        self.bytes += b.data.len() as u64 + 24;
        self.sent += 1;
        if self.rng.gen::<f64>() < self.loss {
            self.lost += 1;
            false
        } else {
            true
        }
    }
}

fn budget(label: &str, mbps: f64, contact_s: f64) -> u64 {
    let b = safe_budget_bytes(mbps * 1e6, contact_s * 1000.0, RESERVED_MS, SAFETY_FACTOR);
    println!(
        "  {label}: {mbps} Mbps for about {contact_s} s, safe budget {:.2} MB",
        b as f64 / 1e6
    );
    b
}

/// Relay to relay: the receiver lists what it holds, the sender sends what is
/// missing (stripe by stripe, round robin), and lost blocks are re-offered on the
/// next round. Stops at the budget, or at `cut_after` bytes (a link cut).
fn relay(
    from: &Carrier,
    to: &mut Carrier,
    air: &mut Air,
    budget: u64,
    cut_after: Option<u64>,
) -> usize {
    let limit = cut_after.map_or(budget, |c| c.min(budget));
    let (mut used, mut got) = (0u64, 0usize);
    loop {
        let mut order: Vec<&Block> = from
            .blocks
            .values()
            .filter(|b| !to.blocks.contains_key(&(b.stripe, b.index)))
            .collect();
        if order.is_empty() {
            return got;
        }
        order.sort_by_key(|b| (b.index, b.stripe)); // spread across stripes first
        for b in order {
            let cost = b.data.len() as u64 + 24;
            if used + cost > limit {
                return got;
            }
            used += cost;
            if air.send(b) {
                to.blocks.insert((b.stripe, b.index), b.clone());
                got += 1;
            }
        }
    }
}

/// Carrier to recipient: the recipient sends its inventory first, the carrier
/// sends only blocks for stripes that still need them.
fn deliver(
    from: &Carrier,
    bob: &mut Reconstructor,
    air: &mut Air,
    budget: u64,
    rounds: usize,
) -> (usize, usize) {
    let (mut used, mut new, mut skipped) = (0u64, 0usize, 0usize);
    for round in 0..rounds {
        let inv = bob.inventory().clone();
        let header = bob.header().clone();
        let mut sent_any = false;
        for b in from.blocks.values() {
            if inv.has(header.block_no(b.stripe, b.index)) || !bob.wants(b.stripe) {
                if round == 0 {
                    skipped += 1;
                }
                continue;
            }
            let cost = b.data.len() as u64 + 24;
            if used + cost > budget {
                return (new, skipped);
            }
            used += cost;
            sent_any = true;
            if air.send(b) {
                if let Ok(BlockAccepted::New { .. }) = bob.accept(b) {
                    new += 1;
                }
            }
        }
        if !sent_any || bob.is_recoverable() {
            break;
        }
    }
    (new, skipped)
}

fn synthetic_photo() -> Vec<u8> {
    // A 1024x768 PPM gradient with some texture, so every block differs.
    let (w, h) = (1024usize, 768usize);
    let mut v = format!("P6\n{w} {h}\n255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            let n = ((x * 7919) ^ (y * 104_729)) as u32;
            v.push((x * 255 / w) as u8 ^ (n & 0x0f) as u8);
            v.push((y * 255 / h) as u8);
            v.push((255 - x * 255 / w) as u8 ^ ((n >> 4) & 0x0f) as u8);
        }
    }
    v
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (mut photo_path, mut out, mut loss, mut seed) = (
        None::<PathBuf>,
        PathBuf::from("unbroken-image-out"),
        0.08,
        7u64,
    );
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out" => out = PathBuf::from(args.next().ok_or("--out needs a value")?),
            "--loss" => loss = args.next().ok_or("--loss needs a value")?.parse()?,
            "--seed" => seed = args.next().ok_or("--seed needs a value")?.parse()?,
            p => photo_path = Some(PathBuf::from(p)),
        }
    }
    let photo = match &photo_path {
        Some(p) => std::fs::read(p)?,
        None => synthetic_photo(),
    };
    let original_hash = continuity::sha256(&photo);
    println!("THE UNBROKEN IMAGE");
    println!(
        "Photo: {} bytes, SHA-256 {}",
        photo.len(),
        hex::encode(original_hash)
    );

    // 1. Alice encrypts end to end for Bob. Relays only ever see ciphertext.
    let alice = Identity::generate("Alice");
    let bob = Identity::generate("Bob");
    let object_id: [u8; 16] = rand::random();
    let sealed = leap_aegis::seal(&alice, &bob.public(), &object_id, &photo)?;
    let (header, blocks) = continuity::encode(object_id, &sealed, ContinuityParams::default())?;
    println!(
        "\n1. Alice encrypts for Bob and cuts the ciphertext into {} blocks ({} stripes of {}+{} x {} KiB)",
        blocks.len(),
        header.stripes,
        header.data_blocks,
        header.recovery_blocks,
        header.block_size / 1024
    );
    let header_bytes = prost::Message::encode_to_vec(&header);
    let header = <ObjectHeader as prost::Message>::decode(header_bytes.as_slice())?; // as Bob would receive it

    let mut air = Air {
        rng: ChaCha8Rng::seed_from_u64(seed),
        loss,
        bytes: 0,
        sent: 0,
        lost: 0,
    };
    let mut alice_store = Carrier {
        name: "Alice",
        ..Default::default()
    };
    for b in blocks {
        alice_store.blocks.insert((b.stripe, b.index), b);
    }
    let mut r1 = Carrier {
        name: "Relay 1",
        ..Default::default()
    };
    let mut r2 = Carrier {
        name: "Relay 2",
        ..Default::default()
    };
    let mut r3 = Carrier {
        name: "Relay 3",
        ..Default::default()
    };
    let mut bob_rx = Reconstructor::new(header.clone())?;

    println!("\n2. Contacts (radio loss {:.0} % per block)", loss * 100.0);
    let b = budget("Alice meets Relay 1", 5.0, 10.0);
    let n = relay(&alice_store, &mut r1, &mut air, b, None);
    println!("     {} now holds {n} blocks", r1.name);

    let b = budget("Relay 1 meets Relay 2", 5.0, 6.0);
    let cut = b * 4 / 10;
    let n = relay(&r1, &mut r2, &mut air, b, Some(cut));
    println!(
        "     LINK CUT after {:.2} MB: Relay 2 walked away holding {n} blocks",
        cut as f64 / 1e6
    );

    let b = budget("Relay 2 meets Bob", 5.0, 6.0);
    let (n, _) = deliver(&r2, &mut bob_rx, &mut air, b, 1);
    println!(
        "     Bob accepted {n} blocks, progress {:.0} %, recoverable: {}",
        bob_rx.progress() * 100.0,
        bob_rx.is_recoverable()
    );

    let b = budget("Relay 1 meets Relay 3", 5.0, 10.0);
    let n = relay(&r1, &mut r3, &mut air, b, None);
    println!("     {} now holds {n} blocks", r3.name);

    let b = budget("Relay 3 meets Bob", 5.0, 8.0);
    let (n, skipped) = deliver(&r3, &mut bob_rx, &mut air, b, 4);
    println!(
        "     Bob sent his block list first, so Relay 3 skipped {skipped} blocks Bob had or no longer needed; Bob accepted {n}"
    );
    println!(
        "     Progress {:.0} %, recoverable: {}",
        bob_rx.progress() * 100.0,
        bob_rx.is_recoverable()
    );

    if !bob_rx.is_recoverable() {
        println!("\nNot enough blocks reached Bob with these settings. Try a lower --loss.");
        std::process::exit(2);
    }

    // 3. Rebuild, check the ciphertext hash, then decrypt and check the photo hash.
    let rebuilt = bob_rx.reconstruct()?;
    let received = leap_aegis::open(&bob, &alice.public(), &object_id, &rebuilt)?;
    let received_hash = continuity::sha256(&received);
    std::fs::create_dir_all(&out)?;
    let ext = photo_path
        .as_ref()
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .unwrap_or("ppm");
    std::fs::write(out.join(format!("sent.{ext}")), &photo)?;
    std::fs::write(out.join(format!("received.{ext}")), &received)?;

    println!("\n3. Bob rebuilds the ciphertext (Reed-Solomon), verifies its SHA-256, decrypts and checks the signature");
    println!("   Sent     SHA-256 {}", hex::encode(original_hash));
    println!("   Received SHA-256 {}", hex::encode(received_hash));
    println!(
        "   Air: {} block transmissions, {} lost, {:.2} MB on air for a {:.2} MB photo",
        air.sent,
        air.lost,
        air.bytes as f64 / 1e6,
        photo.len() as f64 / 1e6
    );
    if received_hash == original_hash && received == photo {
        println!(
            "\nMATCH: the image arrived bit-for-bit intact. Files written to {}",
            out.display()
        );
        Ok(())
    } else {
        println!("\nMISMATCH");
        std::process::exit(1);
    }
}
