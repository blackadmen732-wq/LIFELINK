# LIFELINK architecture

LIFELINK is an offline-first messenger. Phones pass encrypted messages to each other over short-range radio, and messages hop through other LIFELINK phones (including strangers' phones) until they reach the recipient. The protocol underneath is **LEAP**. Everything that decides *what* to send, *to whom* and *when* lives in a Rust core shared by the Android and iOS apps; the apps only own the radio and the screen.

```
 Android (Kotlin, Compose)          iOS (Swift, SwiftUI)
 Nearby Connections adapter          MultipeerConnectivity adapter
            \                               /
             +---------- leap-ffi ---------+      UniFFI bindings
                          |
                      leap-node                    one LEAP node = the engine
   +--------+--------+--------+--------+--------+--------+
 identity  aegis   relay    vault    echo   sentinel  media (PRISM)
           beacon  velocity horizon  find   vector    core
```

## How a message travels

1. **Send.** `LeapNode::send_text` builds a `Body` (text, an acknowledgement secret, a timestamp), encrypts it for the recipient with AEGIS, wraps it in a `Packet` with a plain header (ids, priority, TTL, hop count, an acknowledgement commitment) and stores it in the VAULT.
2. **Meet a phone.** When the radio connects to a peer, both sides exchange a `hello` frame: a summary of message ids held, acknowledgements known, PRoPHET delivery predictabilities, current neighbours and whether the phone is willing to relay (battery and consent).
3. **Decide.** For every stored packet, RELAY picks an action against that peer: send directly to the recipient (*Direct*), hand to a phone that is next to the recipient (*Express*), split copies (*Pulse*), hand over custody (*Carry*), or keep it. LIFELINK's default policy `LeapCost` scores each action with the cost model below.
4. **Schedule.** VELOCITY orders what fits in the contact. Acknowledgements and control frames always go first; the rest share bandwidth across four lanes (High 8, Normal 4, Background 2, Bulk 1 by deficit round robin), so a photo never blocks a text and nothing starves. A large file is sent one chunk at a time, so a text that arrives mid-transfer jumps ahead at the next chunk.
5. **Relay.** A relay stores the packet without being able to read it, and repeats steps 2 to 4 with the phones it meets.
6. **Deliver and acknowledge.** The recipient opens the packet (signature, decryption, replay check), shows it once even if several copies arrive, and returns an acknowledgement that carries the secret from inside the encrypted body. Only the true recipient can know that secret, and any phone can check it against the commitment in the header, so relays delete their copies on seeing it and forged acknowledgements are rejected.

## Subsystems

| Crate | Name in the design | What it does | Status |
|---|---|---|---|
| `leap-core` | LEAP | Packet format (protobuf), ids, priorities, TTL, duplicate cache, clocks | Implemented, unit tested |
| `leap-identity` | IDENTITY | Ed25519 signing + X25519 key per account, node id from the public key, signed contact cards, safety numbers | Implemented, unit tested |
| `leap-aegis` | AEGIS | Per-message end-to-end encryption (ephemeral X25519, HKDF-SHA256, ChaCha20-Poly1305, Ed25519 signature), length padding, replay guard, at-rest encryption | Implemented, unit tested. No forward-secret ratchet yet |
| `leap-beacon` | BEACON | Rotating beacons and the neighbour table | Implemented, unit tested; not yet on a real radio |
| `leap-transport` | (link layer) | Abstraction over BLE, Bluetooth, Wi-Fi Direct/Aware, local Wi-Fi, internet; link profiles | Abstraction only; the apps' adapters are the real links |
| `leap-velocity` | VELOCITY | Five-lane scheduler, transfer-time estimates, contact budget, contact-length predictor, deadline score | Implemented, unit tested |
| `leap-relay` | RELAY | Routing policies: `LeapCost` (cost model), `LeapAdaptive` (heuristic), and baselines Epidemic, Spray and Wait, PRoPHET | Implemented, unit tested, compared in the simulator |
| `leap-vault` | VAULT | Bounded store-and-forward buffer with priority-aware eviction, encrypted persistence | Implemented, unit tested |
| `leap-echo` | ECHO | Hash-lock acknowledgements and message status | Implemented, unit tested |
| `leap-sentinel` | SENTINEL | Crowd levels, Crowd Mode copy budgets, per-peer rate limits, low-battery relay consent | Implemented, unit tested |
| `leap-media` | PRISM | Preview-first tiers (thumbnail, preview, optimized, original), resumable chunks, and Continuity: Reed-Solomon blocks with end-to-end SHA-256 | Implemented, unit tested |
| `leap-horizon` | HORIZON | Density model, opt-in internet gateways, rendezvous mailboxes, bounded route racing, anchor profile | Building blocks implemented and unit tested; not yet wired into `leap-node` |
| `leap-find`, `leap-vector` | FIND / VECTOR | Consent-based friend finding and range fusion | Logic implemented and unit tested; no phone sensors connected |
| `leap-node` | (engine) | Ties the above into one node the apps embed | Implemented; integration tests run several nodes in memory |
| `leap-simulator` | | Crowd simulator comparing LEAP with the baselines on identical seeds | Implemented |
| `leap-ffi` | | UniFFI bridge for Kotlin and Swift | Implemented and tested from Rust; bindings generated |

## The routing cost model (`leap-relay/src/cost.rs`)

For each possible action *a* with a peer, `LeapCost` estimates

```
J(a) = urgency × E[T_a]  +  λ × P_fail(a)  +  μ × E_a  +  ν × B_a
```

- **E[T_a]**, expected delivery time. Contact rates come from PRoPHET predictabilities: a holder with predictability *P* toward the recipient is modelled as meeting it at rate `(P + p0)(1 + ln c) / T_enc` when it holds *c* copies. Holding, splitting and handing over change who holds how many copies, which changes the combined rate.
- **P_fail(a)**, the chance the transfer does not finish before the contact ends (transfer time vs predicted contact length).
- **E_a**, energy, weighted up as the battery falls.
- **B_a**, airtime, weighted up as the crowd level rises.

The urgency weight comes from the message priority, so a text cares much more about time than a background photo does. Direct delivery to the recipient and the user's low-battery consent are hard rules, not costs. All weights live in `CostWeights` and are first guesses meant to be tuned in the simulator; they are not fitted to real data.

## Live paths

When a text is created, a LEAP phone also asks whether a live path of connected phones reaches the recipient right now, the way on-demand ad hoc routing protocols (AODV-style route request and reply) work. If one exists, the text walks it hop by hop at radio speed. The store-carry-forward copies stay in place as the fallback, so a broken path costs nothing but the discovery bytes. In the simulator this is what moves most multi-hop texts under one second when a path exists. In `leap-node` the equivalent today is Express (a neighbour that is next to the recipient); a full multi-hop route request is modelled in the simulator but not yet in the node.

## PRISM Continuity (`leap-media/src/continuity.rs`)

Large files are encrypted end to end first, then cut into stripes of 16 data blocks of 16 KiB, and each stripe gets 4 Reed-Solomon recovery blocks. Any 16 of a stripe's 20 blocks rebuild it, so blocks can arrive from different relays, in any order, with some lost. Peers exchange a compact bitmap of which blocks they hold, so a carrier sends only what is missing and stops sending a stripe once the receiver has 16 of its blocks. After rebuilding, the receiver checks a SHA-256 of the whole encrypted object; then AEGIS decryption checks the signature and authentication tag. `unbroken-image` demonstrates the whole path.

## Contact budget (`leap-velocity/src/contact.rs`)

`B_safe = η × R × max(0, T − S)`: what can safely be sent in a contact of predicted length *T* at throughput *R*, keeping a safety factor η = 0.7 and reserving S = 300 ms for set-up and acknowledgements. For 5 Mbps and 3 s this gives 1,181,250 bytes. `ContactPredictor` estimates *T* from the history of contact lengths and the trend of signal strength.

## HORIZON (`leap-horizon`)

- **Density model.** Expected neighbours in range for a crowd: for the plan's example (50,000 people, 5 % installed, 50 % active, 20 m radius over 25 ha) it reproduces 1,250 active phones and about 6.3 in range.
- **Gateways.** A phone that has internet may, only if its owner opts in, forward small encrypted messages for others, within a daily allowance, above a battery floor and only on unmetered connections by default.
- **Rendezvous mailboxes.** Two contacts derive the same mailbox address each day from their shared secret, so messages can wait at an internet mailbox without the server learning who talks to whom.
- **Route racing.** Send on at most two routes at once when the best route is not reliable enough on its own; the first authenticated acknowledgement cancels the other attempt, and duplicate suppression hides the second copy.

These are tested building blocks. Gateways are exercised in the simulator; mailboxes and racing are not yet connected to `leap-node` or to any server.

## What the apps do

Each app holds one `LifelinkEngine` (from `leap-ffi`). The radio adapter advertises the phone's node id, connects to nearby LIFELINK phones, calls `on_neighbor`, sends `hello`, passes every received frame to `on_frame`, and every half second (and after every send or receive) sends whatever `drain_for` returns. The identity secret is kept in the Android Keystore or the iOS Keychain. See the README for what has and has not been tested.
