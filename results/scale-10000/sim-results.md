### scale-10000 — 10000 phones, 2000 m × 2000 m, range 20 m, 10 min, 1 seed(s)

Texts whose recipient had a live path (≤ 20 hops) when sent: 14.2% ± 0.0.

| Policy | Text delivered | Text median | Text p95 | Texts < 1 s | Live-path texts < 1 s | Photo preview | Photo complete | Transmissions / delivered | Bytes / delivered | Buffer drops | Relay bytes on low-battery phones |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Flooding (epidemic) | 51.2% ± 0.0 | 206 s | 294 s | 0.9% ± 0.0 | 3.1% ± 0.0 | – | – | 9999.2 | 17683 k | 2024 k | 3607125 k |
| Spray and Wait (L=8) | 5.9% ± 0.0 | 155 s | 291 s | 6.5% ± 0.0 | 2.7% ± 0.0 | – | – | 118.4 | 375 k | 0.0 | 4861 k |
| PRoPHET | 3.2% ± 0.0 | 101 s | 285 s | 22.6% ± 0.0 | 5.1% ± 0.0 | – | – | 100.9 | 6771 k | 0.0 | 2230 k |
| LEAP heuristic | 30.8% ± 0.0 | 16 s | 271 s | 24.4% ± 0.0 | 52.9% ± 0.0 | – | – | 48.3 | 8180 k | 0.0 | 2984 k |
| LEAP cost model J(a) | 30.8% ± 0.0 | 16 s | 267 s | 24.6% ± 0.0 | 53.2% ± 0.0 | – | – | 49.0 | 8179 k | 0.0 | 2975 k |

