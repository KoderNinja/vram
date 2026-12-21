# V-RAM benchmark report

- OS: linux 6.18.44-fc-v3140
- CPU: Intel(R) Xeon(R) Processor (4 logical)
- RAM: 16087 MiB, swap: 0 MiB
- rustc 1.97.0 (2d8144b78 2026-07-07); build: release
- Single-threaded; synthetic seeded data (see core/compression/src/datagen.rs). Storage type is not detected automatically.

## Compression (1024 x 4096 B blocks, 5 iterations, seed 0x5652414d)

| data | codec | codec ratio | effective ratio | raw % | comp MB/s | decomp MB/s | comp p50/p99 ns | decomp p50/p99 ns | CPU ns/B (c/d) | verified |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| Random | lz4 | 1.00 | 0.99 | 100 | 4199 | 15716 | 807/1254 | 248/524 | 0.24/0.06 | yes |
| Random | zstd-1 | 1.00 | 0.99 | 100 | 1374 | 14257 | 2767/3529 | 239/306 | 0.73/0.07 | yes |
| Random | zstd-3 | 1.00 | 0.99 | 100 | 1026 | 14792 | 3760/4540 | 240/309 | 0.98/0.07 | yes |
| Random | zstd-9 | 1.00 | 0.99 | 100 | 270 | 14578 | 14720/29274 | 213/349 | 3.70/0.07 | yes |
| Zeros | lz4 | 151.70 | 69.42 | 0 | 9072 | 34581 | 430/493 | 83/100 | 0.11/0.03 | yes |
| Zeros | zstd-1 | 215.58 | 80.31 | 0 | 3611 | 7256 | 1036/1225 | 486/831 | 0.28/0.14 | yes |
| Zeros | zstd-3 | 215.58 | 80.31 | 0 | 3548 | 7356 | 1030/1238 | 464/818 | 0.28/0.14 | yes |
| Zeros | zstd-9 | 215.58 | 80.31 | 0 | 2531 | 7316 | 1485/1690 | 469/816 | 0.40/0.14 | yes |
| Repetitive | lz4 | 75.85 | 47.63 | 0 | 8468 | 2798 | 460/528 | 1356/1415 | 0.12/0.36 | yes |
| Repetitive | zstd-1 | 91.02 | 53.19 | 0 | 3417 | 2685 | 1121/1337 | 1432/1508 | 0.29/0.37 | yes |
| Repetitive | zstd-3 | 91.02 | 53.19 | 0 | 3338 | 2714 | 1121/1298 | 1432/1498 | 0.30/0.37 | yes |
| Repetitive | zstd-9 | 91.02 | 53.19 | 0 | 2933 | 2641 | 1313/1468 | 1432/1527 | 0.34/0.38 | yes |
| Text | lz4 | 2.09 | 2.06 | 0 | 556 | 2473 | 7143/14951 | 1570/1732 | 1.80/0.40 | yes |
| Text | zstd-1 | 3.53 | 3.44 | 0 | 265 | 773 | 15059/29861 | 5136/9984 | 3.78/1.29 | yes |
| Text | zstd-3 | 3.61 | 3.51 | 0 | 246 | 814 | 16193/31021 | 4760/9518 | 4.07/1.23 | yes |
| Text | zstd-9 | 3.75 | 3.64 | 0 | 30 | 865 | 133911/167908 | 4573/9167 | 33.25/1.16 | yes |
| Binary | lz4 | 1.91 | 1.89 | 0 | 580 | 2912 | 6837/15096 | 1318/1982 | 1.72/0.34 | yes |
| Binary | zstd-1 | 2.52 | 2.47 | 0 | 278 | 650 | 14295/28997 | 6078/11017 | 3.59/1.54 | yes |
| Binary | zstd-3 | 2.57 | 2.52 | 0 | 248 | 963 | 16073/31531 | 4115/7373 | 4.04/1.04 | yes |
| Binary | zstd-9 | 2.65 | 2.60 | 0 | 32 | 1014 | 126777/159252 | 3899/4642 | 31.42/0.99 | yes |
| Mixed | lz4 | 2.83 | 2.78 | 15 | 1211 | 4467 | 889/7719 | 1347/1893 | 0.83/0.22 | yes |
| Mixed | zstd-1 | 3.47 | 3.38 | 15 | 563 | 1507 | 3101/19817 | 1442/7154 | 1.78/0.66 | yes |
| Mixed | zstd-3 | 3.51 | 3.42 | 15 | 520 | 1697 | 3824/24870 | 1435/5688 | 1.92/0.59 | yes |
| Mixed | zstd-9 | 3.57 | 3.47 | 15 | 72 | 1725 | 16053/161579 | 1443/5349 | 13.88/0.58 | yes |

## Accounting overhead

LinuxAdapter::snapshot (one full sample) over 1000 runs: p50 45.1 µs, p95 61.8 µs, p99 74.7 µs, max 189.8 µs

## Allocation

Allocate + touch 256 MiB (median of 5): 3515 MB/s
