<p align="center"><img src="brand/lifelink-wordmark.png" alt="LIFELINK" height="64"></p>

# LIFELINK

**A messenger that works without signal.** Phones pass encrypted messages to each other over Bluetooth and Wi-Fi, hopping through other LIFELINK phones until the message reaches the person it is for. No SIM, no internet and no central server are needed for local communication.

This repository holds **LEAP**, the protocol and engine behind LIFELINK, written in Rust, plus a crowd simulator, a media-recovery demo, and first Android and iOS app shells.

## Where it stands

| Part | State |
|---|---|
| Rust core: packets, identities, end-to-end encryption, store-and-forward buffer, unforgeable acknowledgements, five priority lanes, routing policies, crowd mode, preview-first media, erasure-coded media | Implemented and tested in Rust (107 tests passing) |
| `leap-node`: the engine that ties the core together | Implemented; integration tests run several phones in memory (direct, multi-hop through strangers, tampering, duplicates, acknowledgements, photos) |
| Crowd simulator comparing LEAP with flooding, Spray and Wait and PRoPHET | Implemented; results in [`docs/SIMULATION.md`](docs/SIMULATION.md) |
| "The Unbroken Image" demo | Runs: a photo crosses three relays with a cut link and arrives with a matching SHA-256 |
| HORIZON building blocks (density model, opt-in internet gateways, rendezvous mailboxes, route racing) | Implemented and unit tested; gateways are in the simulator, the rest are not yet wired into the engine |
| Phone bridge (`leap-ffi`, UniFFI) | Implemented and tested from Rust; Kotlin and Swift bindings generated |
| Android app (Kotlin, Compose, Nearby Connections) | **Written but not yet built or run.** Needs Android Studio and two or more real phones |
| iOS app (Swift, SwiftUI, MultipeerConnectivity) | **Written but not yet built or run.** Needs a Mac with Xcode and two or more iPhones |
| Friend finding (FIND, VECTOR) | Logic and tests only; not connected to phone sensors |

Nothing here has been measured on real phones yet.

## Try it

You need Rust (stable). From the repository root:

```bash
cargo test --release --workspace                         # every test
cargo run --release -p leap-node --bin unbroken-image    # the Unbroken Image demo
cargo run --release -p leap-simulator --bin leap-sim -- --quick   # a short simulation (about 2 minutes)
cargo run --release -p leap-simulator --bin leap-sim -- --seeds 3 --out results   # the full comparison
```

`unbroken-image` takes an optional photo path (`unbroken-image my-photo.jpg`), `--loss 0.15` to raise the radio loss, and `--seed N`. It writes the sent and received files to `unbroken-image-out/`.

### The Unbroken Image

1. Alice encrypts a photo end to end for Bob, then cuts the ciphertext into blocks: stripes of 16 data blocks plus 4 recovery blocks.
2. Relay 1 picks the blocks up. Relay 1 starts passing them to Relay 2, but the link is cut partway through.
3. Relay 2 meets Bob and hands over what it has. Bob cannot rebuild the photo yet.
4. Relay 3 got the blocks from Relay 1 and later meets Bob. Bob sends a list of the blocks he already has, so Relay 3 sends only the missing ones.
5. Bob rebuilds the ciphertext from any 16 blocks of each stripe, checks its SHA-256, decrypts it and verifies the signature. The SHA-256 of the received photo matches the original.

The radio in this demo is modelled (byte budgets and random loss); the cryptography, erasure coding and integrity checks are the real code.

### The phone apps

```bash
scripts/build-android.sh   # Rust library for Android + Kotlin bindings, then open apps/android in Android Studio
scripts/build-ios.sh       # XCFramework + Swift bindings, then run xcodegen in apps/ios and open the project
```

Both apps show the LIFELINK chat screen, let you copy your contact card and paste a friend's, and run the mesh in the background (a foreground service on Android). Contacts are added by pasting a card; QR scanning, photos, locations and friend finding are not in the app shells yet.

## How it works

Each phone holds a LEAP node. When two LIFELINK phones meet, they exchange a short summary (which messages each holds, which acknowledgements each has seen, how likely each is to meet others) and the routing policy decides what to pass on. Messages are encrypted for the recipient before they leave the sender, so relays carry them without being able to read or alter them. When the recipient gets a message, it returns an acknowledgement that only the true recipient could produce, and relays delete their copies when they see it.

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md): the subsystems, the message path, the routing cost model, erasure-coded media and HORIZON.
- [`docs/DECISIONS.md`](docs/DECISIONS.md): what we chose, why, and what we would revisit.
- [`docs/SIMULATION.md`](docs/SIMULATION.md): how the simulator works, what it showed, and where LEAP is weaker.

### Simulation summary

In a simulated 1,000-phone concert, LEAP delivered every text in all three seeds with a median of 0.82 s, against 98.6 % and a 183 s median for the best baseline (Spray and Wait). In a spread-out 300-phone festival it delivered 96.5 to 97.3 % against 85.8 to 90.8 % for the baselines. It is weaker on full-size photos (Spray and Wait completed more) and in very sparse areas (flooding delivered more). These are results from a simplified model, not from phones; see `docs/SIMULATION.md` for the details and limits.

## Repository layout

```
crates/
  leap-core       packet format, ids, priorities, duplicate cache
  leap-identity   accounts, contact cards, safety numbers
  leap-aegis      end-to-end encryption, replay protection, at-rest encryption
  leap-beacon     neighbour discovery
  leap-transport  link abstraction
  leap-velocity   priority scheduling, transfer estimates, contact budget
  leap-relay      routing policies (LEAP and the baselines)
  leap-vault      store-and-forward buffer
  leap-echo       acknowledgements and message status
  leap-sentinel   crowd mode, rate limits, battery consent
  leap-media      PRISM: preview-first media and erasure-coded blocks
  leap-horizon    density model, gateways, mailboxes, route racing
  leap-find       friend finding
  leap-vector     range estimation
  leap-node       the engine (and the unbroken-image demo)
  leap-simulator  crowd simulator (leap-sim)
  leap-ffi        Kotlin / Swift bridge
apps/android      Android app shell
apps/ios          iOS app shell
results/          simulator output
docs/             architecture, decisions, simulation
```

## Performance goals

These are the engineering goals from the LIFELINK plan. **None of them has been achieved or verified on real devices yet.**

| Goal | Notes |
|---|---|
| Direct text delivery over an established link in under 1 s | To be measured on phones |
| 95 %+ delivery in defined connected test scenarios | To be measured on phones |
| Zero duplicate messages shown to a recipient | Designed in (duplicate suppression); to be confirmed on phones |
| Simulation of 10,000 participating devices | One 10-minute, single-seed run so far (see `docs/SIMULATION.md`); more seeds and longer runs needed |
| 100 MB resumable attachment transfer | Not yet benchmarked |
| 50 ms local queue and interface response; 60 to 120 FPS interface | Not yet measured; app shells only |
| No mandatory central server for local communication | Holds by design: local messaging needs no server |

## Security notes

Encryption and signatures use established, audited Rust crates (`ed25519-dalek`, `x25519-dalek`, `chacha20poly1305`, `hkdf`, `sha2`, `blake3`); LIFELINK does not implement its own cryptographic primitives. Known gaps: no forward secrecy yet, and sender and recipient ids are visible to relays so they can route. This code has not had a security review.

## AI assistance disclosure

LIFELINK's concept, product direction, architecture plan, subsystem names, branding, priorities and performance goals are the LIFELINK team's own work. The code, tests, simulator, demo, app shells and documentation in this branch were drafted with an AI coding assistant working from the team's written specification and instructions. The team reviews and approves every change before it is merged. Commits made with AI assistance carry a co-author line saying so.
