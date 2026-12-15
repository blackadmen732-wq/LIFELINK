# Engineering decisions

Each entry says what we chose, why, and what we would revisit. None of the techniques here is new; LIFELINK combines well-known ideas from delay-tolerant and ad hoc networking for a crowd messenger.

## 1. One Rust core, thin native apps
**Choice.** All protocol logic (routing, encryption, storage, acknowledgements, scheduling) is in Rust and shared through UniFFI. Kotlin and Swift only handle the radio and the UI.
**Why.** One implementation to test and simulate; the simulator runs the same routing policies the phones will. Rust gives memory safety for code that parses bytes from strangers.
**Revisit.** If UniFFI call overhead shows up when frames are small and frequent, batch frames per call.

## 2. Audited crypto crates only, nothing home-made
**Choice.** Ed25519 (`ed25519-dalek`), X25519 (`x25519-dalek`), HKDF-SHA256 (`hkdf`, `sha2`), ChaCha20-Poly1305 (`chacha20poly1305`), BLAKE3 for ids and commitments. AEGIS only composes them: ephemeral-static key agreement per message, header bound as associated data, signature over the whole envelope.
**Why.** Relays are strangers, so every byte from the radio is untrusted.
**Known limits.** No forward secrecy or post-compromise security yet (a Double Ratchet or MLS-style session would add them once two phones have talked). Sender and recipient ids are visible in the header so relays can route; hiding them is future work. Sizes are padded to buckets, so relays learn only a size class.

## 3. Hash-lock acknowledgements
**Choice.** The sender puts a random secret inside the encrypted body and its BLAKE3 hash in the header. The recipient's acknowledgement reveals the secret.
**Why.** Any relay can verify an acknowledgement without keys, delete its copy, and pass the acknowledgement on. A relay cannot forge one, so it cannot trick others into dropping a message.

## 4. Routing: a cost model, with the heuristic kept for comparison
**Choice.** The default policy `LeapCost` picks the action with the lowest `J(a) = urgency·E[T] + λ·P_fail + μ·Energy + ν·Airtime`. The simpler `LeapAdaptive` heuristic is kept and simulated alongside it.
**Why.** The plan asked for a single explainable model that trades speed against battery and airtime. Keeping the heuristic shows honestly whether the model earns its complexity.
**What the simulator shows so far.** The two perform within a few percent of each other; the cost model does not clearly win yet. Its weights are first guesses and need tuning.
**No machine learning in the routing path.** Prediction is PRoPHET plus simple contact-length and signal-trend estimates, all cheap Rust code.

## 5. Live-path discovery in front of store-carry-forward
**Choice.** For texts, LEAP first looks for a path of currently connected phones (route request and reply, AODV-style) and uses it if found; DTN copies stay as the fallback.
**Why.** Pure delay-tolerant routing waits for phones to move, even when a chain of connected phones already reaches the recipient. In the simulated concert, a live path existed for about 95 % of texts, but without discovery only about 30 % of those arrived within a second.
**Cost.** Discovery bytes (counted in the simulator as 32 bytes per phone the request reaches plus 32 per hop of the reply), and CPU on large crowds.
**Revisit.** Limit how far a request floods in Crowd Mode; cache routes between messages.

## 6. Five priority lanes with weighted fair sharing
**Choice.** Control (acks, receipts) is strict priority. High (text, location), Normal (voice notes, previews), Background (full photos, documents) and Bulk (video) share by deficit round robin with weights 8:4:2:1. Media moves in chunks so a new text overtakes at the next chunk boundary.
**Why.** Strict priority would starve photos in a busy crowd; equal sharing would slow texts. Weighted sharing gives a bound for both.

## 7. Erasure-coded media (PRISM Continuity)
**Choice.** Reed-Solomon over GF(2^8), 16 data + 4 recovery blocks per stripe, 16 KiB blocks, via the `reed-solomon-erasure` crate. SHA-256 over the whole encrypted object.
**Why.** Blocks can come from different carriers and some will be lost; any 16 of 20 rebuild a stripe, so no single carrier or link is critical, at 25 % extra bytes.
**Alternatives.** Fountain codes such as RaptorQ (`raptorq` crate) avoid a fixed rate and may suit many carriers better; worth benchmarking next. Block size and the 16+4 ratio should be tuned in the simulator.

## 8. Gateways and mailboxes are opt-in and privacy-preserving
**Choice.** A phone only acts as an internet gateway if its owner turns it on, within a data allowance and battery floor. Mailbox addresses are derived daily from a secret shared by two contacts.
**Why.** Relaying someone else's traffic over your mobile data must be a choice; the mailbox server should not learn the social graph.

## 9. Simulator design
**Choice.** A time-stepped crowd simulator (random waypoint toward hotspots, disc radio range, a shared airtime token bucket per phone) that runs the real routing policies from `leap-relay`, with identical seeds and identical traffic for every policy.
**Why.** Fair comparison: only the routing differs between runs.
**Limits.** The radio model is simple (no interference model, fixed range, fixed throughput). Results compare policies under the same assumptions; they are not predictions of real-phone performance.

## 10. Branches and review
Work happens on `feature/` branches; nothing is merged to `main` without the team's review and approval.
