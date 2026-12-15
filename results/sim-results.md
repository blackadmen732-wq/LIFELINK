### festival — 300 phones, 1000 m × 1000 m, range 30 m, 60 min, 3 seed(s)

Texts whose recipient had a live path (≤ 20 hops) when sent: 12.8% ± 8.8.

| Policy | Text delivered | Text median | Text p95 | Texts < 1 s | Live-path texts < 1 s | Photo preview | Photo complete | Transmissions / delivered | Bytes / delivered | Buffer drops | Relay bytes on low-battery phones |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Flooding (epidemic) | 89.1% ± 1.7 | 1158 s | 1711 s | 2.0% ± 1.6 | 13.3% ± 3.3 | 85.0% ± 3.1 | 15.3% ± 0.8 | 306.4 | 3516 k | 294 k | 1001908 k |
| Spray and Wait (L=8) | 90.8% ± 2.7 | 536 s | 1543 s | 2.9% ± 1.2 | 24.3% ± 10.3 | 90.6% ± 2.5 | 82.3% ± 3.5 | 8.7 | 175 k | 17.3 | 74168 k |
| PRoPHET | 85.8% ± 2.9 | 790 s | 1627 s | 2.4% ± 1.7 | 16.6% ± 2.8 | 86.6% ± 1.2 | 61.9% ± 2.6 | 82.5 | 1380 k | 74 k | 567655 k |
| LEAP heuristic | 97.3% ± 1.9 | 338 s | 1327 s | 9.4% ± 6.4 | 72.3% ± 1.0 | 86.8% ± 3.6 | 55.9% ± 4.2 | 23.8 | 424 k | 0.0 | 1274 k |
| LEAP cost model J(a) | 96.5% ± 2.8 | 346 s | 1344 s | 9.6% ± 6.6 | 72.3% ± 1.9 | 84.8% ± 3.5 | 52.8% ± 4.2 | 25.1 | 461 k | 0.0 | 1324 k |

### concert — 1000 phones, 300 m × 300 m, range 20 m, 30 min, 3 seed(s)

Texts whose recipient had a live path (≤ 20 hops) when sent: 93.7% ± 0.4.

| Policy | Text delivered | Text median | Text p95 | Texts < 1 s | Live-path texts < 1 s | Photo preview | Photo complete | Transmissions / delivered | Bytes / delivered | Buffer drops | Relay bytes on low-battery phones |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Flooding (epidemic) | 83.0% ± 1.5 | 595 s | 875 s | 1.4% ± 0.2 | 1.2% ± 0.2 | 26.0% ± 1.0 | 0.1% ± 0.1 | 977.6 | 9174 k | 597 k | 971456 k |
| Spray and Wait (L=8) | 98.6% ± 0.3 | 183 s | 610 s | 5.9% ± 0.5 | 6.2% ± 0.6 | 98.2% ± 0.5 | 85.0% ± 4.1 | 8.2 | 303 k | 7506.0 | 180414 k |
| PRoPHET | 86.9% ± 1.0 | 460 s | 846 s | 5.1% ± 0.3 | 4.8% ± 0.3 | 79.8% ± 1.0 | 2.9% ± 0.7 | 201.9 | 2648 k | 36 k | 599724 k |
| LEAP heuristic | 100.0% ± 0.0 | 0.82 s | 13 s | 63.9% ± 1.4 | 68.2% ± 1.2 | 98.6% ± 0.2 | 20.4% ± 3.5 | 27.7 | 613 k | 0.0 | 2150 k |
| LEAP cost model J(a) | 100.0% ± 0.0 | 0.82 s | 12 s | 63.8% ± 0.7 | 68.0% ± 0.5 | 98.5% ± 0.2 | 20.5% ± 3.4 | 28.4 | 626 k | 0.0 | 2126 k |

### sparse — 100 phones, 2000 m × 2000 m, range 40 m, 120 min, 3 seed(s)

Texts whose recipient had a live path (≤ 20 hops) when sent: 0.4% ± 0.4.

| Policy | Text delivered | Text median | Text p95 | Texts < 1 s | Live-path texts < 1 s | Photo preview | Photo complete | Transmissions / delivered | Bytes / delivered | Buffer drops | Relay bytes on low-battery phones |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Flooding (epidemic) | 98.1% ± 1.7 | 1248 s | 2760 s | 0.3% ± 0.3 | 93.3% ± 11.5 | – | – | 98.6 | 125 k | 0.0 | 9113 k |
| Spray and Wait (L=8) | 71.7% ± 3.2 | 1570 s | 3351 s | 0.5% ± 0.4 | 93.3% ± 11.5 | – | – | 10.7 | 14 k | 0.0 | 588 k |
| PRoPHET | 77.6% ± 3.3 | 1952 s | 3405 s | 0.4% ± 0.4 | 93.3% ± 11.5 | – | – | 50.6 | 63 k | 0.0 | 3391 k |
| LEAP heuristic | 78.5% ± 3.0 | 1550 s | 3279 s | 0.4% ± 0.4 | 93.3% ± 11.5 | – | – | 20.4 | 55 k | 0.0 | 3072.0 |
| LEAP cost model J(a) | 76.6% ± 2.4 | 1647 s | 3355 s | 0.4% ± 0.4 | 93.3% ± 11.5 | – | – | 28.8 | 65 k | 0.0 | 2730.7 |

### festival+gateways — 300 phones, 1000 m × 1000 m, range 30 m, 60 min, 3 seed(s)

Texts whose recipient had a live path (≤ 20 hops) when sent: 12.8% ± 8.8.

| Policy | Text delivered | Text median | Text p95 | Texts < 1 s | Live-path texts < 1 s | Photo preview | Photo complete | Transmissions / delivered | Bytes / delivered | Buffer drops | Relay bytes on low-battery phones |
|---|---|---|---|---|---|---|---|---|---|---|---|
| PRoPHET | 85.8% ± 2.9 | 790 s | 1627 s | 2.4% ± 1.7 | 16.6% ± 2.8 | 86.6% ± 1.2 | 61.9% ± 2.6 | 82.5 | 1380 k | 74 k | 567655 k |
| LEAP heuristic | 97.9% ± 2.3 | 296 s | 1238 s | 9.5% ± 6.7 | 71.7% ± 1.1 | 90.9% ± 5.3 | 66.3% ± 13.0 | 21.4 | 378 k | 0.0 | 1110 k |
| LEAP cost model J(a) | 97.2% ± 3.0 | 308 s | 1266 s | 9.7% ± 6.8 | 73.2% ± 1.3 | 90.0% ± 6.3 | 64.8% ± 11.9 | 22.1 | 403 k | 0.0 | 1170 k |

