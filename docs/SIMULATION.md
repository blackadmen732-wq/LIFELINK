# Simulation results

These numbers come from `leap-simulator`, a model of phones moving in a crowd. They compare routing policies under identical conditions. They are **not** measurements on real phones, and they do not show that any target in the plan has been met.

Reproduce with:

```
cargo run --release -p leap-simulator --bin leap-sim -- --seeds 3 --out results
```

Full tables (mean ± standard deviation over 3 seeds) are in [`results/sim-results.md`](../results/sim-results.md), raw numbers in `results/sim-results.json`.

## Set-up

- **Same seeds, same traffic.** For a given seed every policy sees exactly the same movement and the same messages; only the routing differs.
- **Movement.** Random waypoint, biased toward a few hotspots (stages, food areas).
- **Radio.** A disc model: two phones are connected when closer than the range. Each phone has an airtime token bucket of 31,250 bytes/s (250 kbit/s, a conservative Bluetooth figure) shared with its neighbours, and each hop takes 50 ms. No interference model, no signal fading.
- **Traffic.** People in friend groups of five. Texts of 1 KB to friends, and in festival and concert, photos sent as a 20 KB preview plus seven 32 KB chunks.
- **Buffers.** 4 MB per phone (2 MB in the concert), TTL 30 minutes (15 in the concert).
- **Policies.** Flooding (epidemic), Spray and Wait (8 copies), PRoPHET, the LEAP heuristic, and the LEAP cost model `J(a)`. Both LEAP variants also use live-path discovery for texts (see `ARCHITECTURE.md`), charged at 32 bytes per phone a route request reaches and 32 bytes per hop of the reply. Only LEAP respects low-battery phones' choice not to relay.

| Scenario | Phones | Area | Range | Length |
|---|---|---|---|---|
| festival | 300 | 1 km × 1 km | 30 m | 60 min |
| concert | 1,000 | 300 m × 300 m | 20 m | 30 min |
| sparse | 100 | 2 km × 2 km | 40 m | 120 min, texts only |
| festival + gateways | 300, 2 % with internet | 1 km × 1 km | 30 m | 60 min |

## What the runs show

**Texts in a dense crowd (concert, 1,000 phones).** Both LEAP variants delivered every text across all three seeds, with a median of 0.82 s and 64 % of all texts under one second. A live chain of phones reached the recipient for 94 % of texts when they were sent; LEAP got 68 % of those through in under a second. The best baseline here, Spray and Wait, delivered 98.6 % with a median of 183 s. Flooding delivered 83 % because it filled buffers and airtime (978 transmissions per delivered message).

**Texts in a spread-out crowd (festival, 300 phones).** LEAP delivered 96.5 to 97.3 % against 85.8 to 90.8 % for the baselines, with a median of about 340 s against 536 s for the best baseline. Few texts had a live path (13 %), so most still waited for people to move.

**Efficiency.** LEAP used about 24 to 28 transmissions per delivered message, against 8 for Spray and Wait, 83 to 202 for PRoPHET and 306 to 978 for flooding. Spray and Wait is the most frugal; LEAP spends more to be faster.

**Battery consent.** Phones marked as low on battery carried about 1 to 2 MB of other people's traffic under LEAP, against hundreds of MB under the baselines, which have no such rule.

**Gateways.** With 2 % of phones as opt-in internet gateways, LEAP's festival text delivery rose slightly (97.2 to 97.9 %) and the median dropped from about 340 s to about 300 s.

## Where LEAP is weaker

- **Full photos.** Spray and Wait completed more full photos: 85 % against about 20 % for LEAP in the concert, and 82 % against 53 to 56 % at the festival. LEAP gets previews through as well as the best baseline (98.6 % in the concert), but the original photo loses airtime to texts, acknowledgements and route discovery. This is the next thing to tune.
- **Sparse areas.** With 100 phones over 4 km², flooding delivered 98 % of texts and LEAP 77 to 79 %, about the same as PRoPHET. When people rarely meet, spending more copies pays off, and LEAP's copy budget is too cautious there.
- **The cost model does not clearly beat the heuristic.** The two LEAP variants are within a few percent of each other on every metric. The weights in `J(a)` are first guesses and have not been tuned.
- **CPU.** Route discovery roughly doubles simulation time in the 1,000-phone concert. On a phone this is one search per text rather than one per simulated phone, but the cost of route requests in a large crowd needs measuring on devices.

## Limits of this model

The radio model is simple; real Bluetooth and Wi-Fi links take time to set up, drop, interfere and vary in speed. Phones' operating systems limit background radio use, especially on iPhone. Movement is synthetic. The simulator is useful for comparing policies and finding weaknesses, and every result here should be checked on real phones before it is quoted as performance.

## Runtimes

The run above took roughly 25 minutes on a shared 4-core machine; the 1,000-phone concert dominated at about 100 to 200 s per run per policy.

## One 10,000-phone run

`leap-sim --scale 10000 --only scale-10000 --seeds 1` (10,000 phones at 2,500 per km², 10 simulated minutes, texts only, one seed; output in `results/scale-10000/`). Each policy took between about 1 and 7 minutes of computer time.

| Policy | Text delivered in 10 min | Median | Transmissions / delivered |
|---|---|---|---|
| Flooding | 51.2 % | 206 s | 9,999 |
| Spray and Wait | 5.9 % | 155 s | 118 |
| PRoPHET | 3.2 % | 101 s | 101 |
| LEAP heuristic | 30.8 % | 16 s | 48 |
| LEAP cost model | 30.8 % | 16 s | 49 |

Ten minutes is short for friends spread over 4 km², so every policy delivered less than in the smaller scenarios. Flooding delivered the most, at about 200 times LEAP's transmissions per delivered text; LEAP delivered five to ten times more than Spray and Wait and PRoPHET and was much faster when it did deliver. This is a single seed, so treat it as a first look at scale, not a result.
