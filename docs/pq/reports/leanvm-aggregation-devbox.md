# leanSPHINCS aggregation on the 16-core Linux devbox (rounds 1–3)

1. **Do proving time and peak memory scale linearly?** Approximately above 128 signatures, especially with SMT: on the six powers of two from 128 to 4,096 the fitted proving exponents are **0.934** (32 threads) and **0.841** (16 threads), and the peak-RSS exponents are **0.944** and **0.934**, respectively. The linear RSS fits over those points add about **11.2 MB per signature** (10.7 MiB), reaching roughly 46.4 GB at 4,096; 4,000 takes only about 35 GB, so the fit is not a per-batch allocation guarantee. Confidence is higher for the broad trend than the exact timing slope: there is fixed overhead at small sizes, and several samples ran under load.
2. **Do proof size and verification time scale logarithmically?** On those same powers of two, proof size adds **14.57 KiB per doubling** (logarithmic fit R² 0.989), from 283.09 to 353.05 KiB; separate claims instead grow exactly **17 + 64N bytes**. Warm verification adds only **0.184–0.218 ms/doubling** depending on producer thread count, and linear-in-N fits better at 32 threads on this range (R² 0.908 vs 0.780); the measured claim-hashing component grows with N. In the much noisier round 3, a warm proof beat single-thread native verification at both **128 and 4,096 signatures**, and beat all-core native verification at **4,096 but not 128**; the precise crossover was not measured.
3. **How well does proving parallelize?** Within one proof, 16 threads gave **3.88–8.31×** speedup and 32 threads **5.76–9.21×** over one thread across N=128, 512 and 2,048, with diminishing returns and some load-sensitive reversals. At N=128, 16 concurrent single-thread proofs took **2.25 s per proof** at the median (loads 2.93–4.14*) versus **1.15 s** alone (load 2.33), about 1.95× longer, but delivered **775 signatures/s** in aggregate instead of about **111 signatures/s** alone; the different loads prevent a clean isolation of hardware contention.
4. **What asynchronous throughput did this machine reach?** The best measured layout was **973 signatures/s** (range **952–986**) for N=512 with **four 8-thread processes** on 16 physical cores with SMT; the best measured one-thread-per-core layout was **826 signatures/s** (817–840), four 4-thread processes at N=128, and the comparable multi-process N=512 one-thread-per-core cases are missing. Completed SMT layouts span **584–973 signatures/s** in median throughput rather than increasing with process count; the data support diminishing returns from more threads or more processes on this box, but don't identify bandwidth as the bottleneck (no counters and background load varied), and the RAM guard blocked one layout. Adding separate machines is a plausible way to raise throughput for independent batches without sharing this box's memory subsystem; multi-host scaling was not measured.
5. **How long after a block can its proof exist?** Cached-input median proving on 32 threads took **72 ms** (load 2.56) and **521 ms** (load 3.14, noisy) at 20 and 400 signatures, and **279 ms** (load 2.50) and **4.47 s** (load 6.79, noisy) at 200 and 4,000 signatures; this excludes queueing and publication. At 4,096 the direct leaf took **4.92 s** (load 10.68, noisy) versus a modeled **6.28 s** for the fastest tested leaf-wave layout plus serial merges (component loads 6.17, 320.42, 311.03). That model favors a direct leaf on this machine, but the recursive path wasn't timed end to end and its merge samples ran under much higher load.

## Method and environment

`framework`: Arch Linux x86_64, kernel `7.2.14-arch1-1`, AMD Ryzen AI Max+ 395, 16 physical cores / 32 logical CPUs, 125 GiB RAM. Commit `b813e6792f81be77b6b6bef8baae539a0426fe48`; release build with leanVM's `-C target-cpu=native`. The successful toolchain was rustup `stable`: `rustc 1.100.1 (20ddd0171 2026-11-25)`, LLVM 23.1.5, and `cargo 1.100.1 (3acc79c0c 2026-11-05)`. The native target reported AVX, AVX2, and AVX-512 subsets `bf16`, `bitalg`, `bw`, `cd`, `dq`, `f`, `ifma`, `vbmi`, `vbmi2`, `vl`, `vnni`, `vp2intersect`, `vpopcntdq`; the [raw log](leanvm-aggregation-devbox-raw.txt.gz) includes the full target feature list and exact build and sample commands. This is not an AVX-512-on/off comparison against the earlier ARM NEON run.

A–D use the experimental prover and inverse-rate logarithm 1; E varies the rate and G uses stable. `lscpu -e` identified siblings `(i, i+16)` for `i=0..15`: 16-thread runs use CPUs `0–15`, and 32-thread runs use both siblings; smaller B masks use the first T physical cores. C partitions whole cores into disjoint contiguous groups (both siblings or only the first per core). The runner used shared `cpu.lock` for builds and input generation and exclusive `cpu.lock` per timed sample or concurrent wave. The first retained sample in each A–C headline series was gated with up to five 30-second retries above load 3; later samples logged their measured load. Retained proving loads in A–C span 1.52–12.77. Round 3 ran approximately 13:43–13:45 PST and exited 0; besides the live mainnet node, an idle Docker devnet was running (three L2 nodes at roughly half a core each and one L1). Recorded D–G loads were **151.05–320.42**, far noisier than rounds 1–2; the devnet's presence alone does not explain those readings. Take cross-round timing comparisons as descriptive, not controlled.

Each completed case retained five samples after discarding one warm-up; each proof is from a fresh process (cached inputs decoded and guest initialized before timing), so peak RSS is the process high-water mark immediately after one proof, not incremental proof memory. Warm verification calls `AggregateProof::verify` on in-memory proof and claims without wire decode. In the tables, a timing is **median [min, max]**, with the one-minute load beside each number as `@load`; `*` marks load >3. A throughput load is the range of measured worker start loads for that wave (shown as one value when equal). Exact loads, command lines, and raw measurements are also in the [raw log](leanvm-aggregation-devbox-raw.txt.gz) and [JSONL](../lv2/results.jsonl). All fits are unweighted least squares over row medians; fit ranges are stated explicitly.

## A. Size sweep

Proof and claims lengths and VM cycles were identical across retained samples at each size and thread configuration. RSS is in decimal GB, shown as median [min, max]. The exact block and window endpoints are additional measured points, not interpolations.

| N | Threads | Prove ms | Verify ms | Peak RSS GB | Proof bytes | Claims bytes | VM cycles |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 32 | 37.04@2.90 [35.80@2.90, 38.92@2.90] | 7.41@2.90 [7.31@2.90, 7.65@2.90] | 0.31 [0.30, 0.32] | 236,304 | 81 | 21,732 |
| 1 | 16 | 33.39@2.83 [25.95@2.76, 36.67@2.83] | 7.34@2.83 [7.19@2.76, 7.56@2.76] | 0.36 [0.36, 0.38] | 236,304 | 81 | 21,732 |
| 2 | 32 | 37.72@2.73 [35.65@2.73, 42.06@2.73] | 7.56@2.73 [7.42@2.73, 8.13@2.73] | 0.30 [0.29, 0.30] | 205,808 | 145 | 27,193 |
| 2 | 16 | 28.65@2.76 [28.42@2.76, 40.06@2.76] | 7.41@2.76 [7.28@2.76, 7.79@2.76] | 0.35 [0.35, 0.36] | 205,808 | 145 | 27,193 |
| 4 | 32 | 38.63@2.67 [37.27@2.67, 44.84@2.67] | 7.59@2.67 [7.51@2.67, 7.63@2.73] | 0.33 [0.32, 0.33] | 233,136 | 273 | 38,123 |
| 4 | 16 | 32.36@2.86 [31.36@2.86, 41.63@2.86] | 7.61@2.86 [7.34@2.86, 7.72@2.86] | 0.39 [0.39, 0.40] | 233,136 | 273 | 38,123 |
| 8 | 32 | 49.04@2.67 [43.64@2.67, 55.76@2.61] | 7.77@2.61 [7.59@2.61, 8.08@2.67] | 0.35 [0.34, 0.35] | 221,824 | 529 | 59,991 |
| 8 | 16 | 50.58@2.95 [34.71@2.86, 55.55@2.86] | 7.50@2.86 [7.34@2.95, 7.98@2.86] | 0.44 [0.43, 0.44] | 221,824 | 529 | 59,991 |
| 16 | 32 | 63.70@2.61 [60.73@2.61, 65.77@2.61] | 7.87@2.61 [7.76@2.61, 8.34@2.61] | 0.52 [0.51, 0.52] | 224,144 | 1,041 | 103,717 |
| 16 | 16 | 79.75@2.95 [55.48@2.95, 82.96@2.95] | 7.63@2.95 [7.57@2.95, 8.62@2.95] | 0.61 [0.60, 0.61] | 224,144 | 1,041 | 103,717 |
| 20 | 32 | 71.88@2.56 [68.28@2.56, 74.52@2.56] | 7.78@2.56 [7.70@2.56, 8.80@2.56] | 0.55 [0.55, 0.55] | 229,536 | 1,297 | 125,630 |
| 20 | 16 | 68.54@2.94 [61.28@2.94, 86.66@2.94] | 7.81@2.94 [7.57@2.94, 8.20@2.94] | 0.62 [0.61, 0.63] | 229,536 | 1,297 | 125,630 |
| 32 | 32 | 89.30@2.52 [76.39@2.52, 98.99@2.56] | 7.76@2.52 [7.70@2.52, 7.80@2.52] | 0.64 [0.64, 0.65] | 259,008 | 2,065 | 191,190 |
| 32 | 16 | 90.14@2.86 [82.33@2.94, 97.22@2.86] | 7.63@2.94 [7.60@2.86, 8.14@2.94] | 0.73 [0.72, 0.74] | 259,008 | 2,065 | 191,190 |
| 64 | 32 | 121.37@2.52 [116.26@4.96*, 126.13@2.52] | 7.89@4.96* [7.85@4.96*, 8.44@4.96*] | 1.00 [0.99, 1.00] | 278,336 | 4,113 | 366,167 |
| 64 | 16 | 138.76@2.79 [131.21@2.86, 173.98@2.86] | 7.73@2.86 [7.61@2.86, 8.18@2.86] | 1.08 [1.07, 1.09] | 278,336 | 4,113 | 366,167 |
| 128 | 32 | 199.69@2.50 [195.98@2.55, 228.90@2.50] | 8.22@2.55 [7.99@2.55, 8.50@2.55] | 1.72 [1.72, 1.75] | 289,888 | 8,209 | 716,118 |
| 128 | 16 | 296.51@2.73 [209.18@2.79, 314.96@2.79] | 7.90@2.79 [7.86@2.79, 8.34@2.73] | 1.80 [1.79, 1.80] | 289,888 | 8,209 | 716,118 |
| 200 | 32 | 278.73@2.50 [273.11@5.18*, 282.02@2.50] | 8.04@5.18* [7.96@5.18*, 8.76@5.18*] | 2.44 [2.43, 2.45] | 274,544 | 12,817 | 1,109,467 |
| 200 | 16 | 435.48@2.73 [314.33@2.73, 443.60@2.73] | 8.12@2.73 [7.91@2.73, 8.21@3.87*] | 2.43 [2.42, 2.44] | 274,544 | 12,817 | 1,109,467 |
| 256 | 32 | 353.68@5.10* [346.90@5.10*, 378.68@2.67] | 7.96@5.10* [7.92@2.67, 8.54@5.10*] | 3.33 [3.32, 3.34] | 299,328 | 16,401 | 1,415,696 |
| 256 | 16 | 431.51@2.33 [386.53@2.33, 515.81@2.36] | 8.18@2.36 [7.97@2.33, 8.31@2.36] | 3.35 [3.33, 3.35] | 299,328 | 16,401 | 1,415,696 |
| 400 | 32 | 520.85@3.14* [509.56@3.14*, 522.68@3.14*] | 8.67@3.14* [8.10@3.05*, 8.91@3.14*] | 4.63 [4.63, 4.63] | 288,064 | 25,617 | 2,202,673 |
| 400 | 16 | 708.52@3.51* [587.79@3.51*, 824.89@3.51*] | 8.31@3.51* [8.16@3.51*, 8.92@3.39*] | 4.64 [4.62, 4.64] | 288,064 | 25,617 | 2,202,673 |
| 512 | 32 | 668.90@2.38 [664.64@4.99*, 672.18@2.38] | 8.16@4.99* [7.95@4.99*, 8.35@4.99*] | 6.14 [6.14, 6.15] | 312,496 | 32,785 | 2,814,756 |
| 512 | 16 | 954.39@3.61* [740.69@2.44, 1,008.20@3.61*] | 8.28@3.61* [8.07@4.36*, 8.83@3.61*] | 6.20 [6.19, 6.20] | 312,496 | 32,785 | 2,814,756 |
| 1,024 | 32 | 1,319.82@5.40* [1,302.74@7.61*, 1,346.23@7.61*] | 8.38@5.40* [8.30@7.61*, 8.70@5.40*] | 11.72 [11.71, 11.72] | 334,736 | 65,553 | 5,612,934 |
| 1,024 | 16 | 1,453.18@3.71* [1,397.38@3.71*, 1,915.85@4.77*] | 8.40@5.83* [8.12@3.71*, 8.93@3.71*] | 11.98 [11.97, 12.01] | 334,736 | 65,553 | 5,612,934 |
| 2,048 | 32 | 2,570.45@2.68 [2,547.71@2.80, 2,633.33@2.78] | 8.70@2.68 [8.61@2.80, 8.78@2.78] | 22.93 [22.92, 22.93] | 346,624 | 131,089 | 11,209,103 |
| 2,048 | 16 | 2,848.14@4.59* [2,734.98@5.52*, 2,993.13@2.98] | 8.88@5.23* [8.72@5.82*, 11.74@5.82*] | 22.81 [22.79, 22.87] | 346,624 | 131,089 | 11,209,103 |
| 4,000 | 32 | 4,467.35@6.79* [4,371.71@6.06*, 4,526.27@2.91] | 8.94@6.79* [8.83@6.41*, 9.34@11.15*] | 35.01 [35.00, 35.02] | 338,544 | 256,017 | 21,877,352 |
| 4,000 | 16 | 4,682.87@4.11* [4,644.31@3.94*, 4,719.94@4.91*] | 8.92@6.68* [8.88@4.02*, 9.09@4.11*] | 34.95 [34.93, 35.07] | 338,544 | 256,017 | 21,877,352 |
| 4,096 | 32 | 4,921.96@10.68* [4,899.25@5.05*, 5,043.83@2.90] | 9.02@7.29* [8.72@11.44*, 9.48@9.75*] | 46.41 [45.39, 46.42] | 361,520 | 262,161 | 22,401,843 |
| 4,096 | 16 | 5,208.06@2.51 [5,146.52@4.59*, 5,277.74@3.67*] | 8.98@4.82* [8.94@5.59*, 9.10@7.17*] | 46.33 [45.41, 46.86] | 361,520 | 262,161 | 22,401,843 |

**Fits.** Power slopes regress `log₂(metric)` on `log₂(N)`; per-doubling increments regress the untransformed metric on `log₂(N)`. RSS slopes in MB/signature use `N` directly. R² for the log-size and log-verification models refers to the untransformed metric.

| Points | Threads | Prove exponent (R²) | RSS exponent | RSS MB/signature | Proof KiB/doubling (R²) | Verify ms/doubling (R²) |
| --- | --- | --- | --- | --- | --- | --- |
| 1–4,096, powers of two | 32 | 0.608 (0.932) | 0.629 | 11.22 | 12.42 (0.918) | 0.111 (0.874) |
| 1–4,096, powers of two | 16 | 0.649 (0.960) | 0.601 | 11.18 | 12.42 (0.918) | 0.132 (0.902) |
| 128–4,096, powers of two | 32 | 0.934 (0.999) | 0.944 | 11.22 | 14.57 (0.989) | 0.184 (0.780) |
| 128–4,096, powers of two | 16 | 0.841 (0.994) | 0.934 | 11.17 | 14.57 (0.989) | 0.218 (0.953) |
| 256–4,096, powers of two | 32 | 0.954 (1.000) | 0.950 | 11.21 | 15.48 (0.991) | 0.267 (0.988) |
| 256–4,096, powers of two | 16 | 0.876 (0.994) | 0.946 | 11.16 | 15.48 (0.991) | 0.220 (0.923) |
| 128–4,096, all nine measured sizes | 32 | 0.932 (0.999) | 0.924 | 9.96 | 14.70 (0.856) | 0.180 (0.732) |
| 128–4,096, all nine measured sizes | 16 | 0.826 (0.995) | 0.918 | 9.93 | 14.70 (0.856) | 0.205 (0.959) |

**Latency at selected measured block/window sizes.** From batch close, exclusive of queueing, signing, cold guest setup, wire I/O, and publication. The 128-signature SMT measurements straddle 200 ms; both measured 400-signature layouts miss it. No maximum batch capacity is inferred.

| N | 32 threads, ms | 16 threads, ms |
| --- | --- | --- |
| 20 | 71.88@2.56 [68.28@2.56, 74.52@2.56] | 68.54@2.94 [61.28@2.94, 86.66@2.94] |
| 64 | 121.37@2.52 [116.26@4.96*, 126.13@2.52] | 138.76@2.79 [131.21@2.86, 173.98@2.86] |
| 128 | 199.69@2.50 [195.98@2.55, 228.90@2.50] | 296.51@2.73 [209.18@2.79, 314.96@2.79] |
| 200 | 278.73@2.50 [273.11@5.18*, 282.02@2.50] | 435.48@2.73 [314.33@2.73, 443.60@2.73] |
| 256 | 353.68@5.10* [346.90@5.10*, 378.68@2.67] | 431.51@2.33 [386.53@2.33, 515.81@2.36] |
| 400 | 520.85@3.14* [509.56@3.14*, 522.68@3.14*] | 708.52@3.51* [587.79@3.51*, 824.89@3.51*] |
| 512 | 668.90@2.38 [664.64@4.99*, 672.18@2.38] | 954.39@3.61* [740.69@2.44, 1,008.20@3.61*] |
| 1,024 | 1,319.82@5.40* [1,302.74@7.61*, 1,346.23@7.61*] | 1,453.18@3.71* [1,397.38@3.71*, 1,915.85@4.77*] |
| 2,048 | 2,570.45@2.68 [2,547.71@2.80, 2,633.33@2.78] | 2,848.14@4.59* [2,734.98@5.52*, 2,993.13@2.98] |
| 4,000 | 4,467.35@6.79* [4,371.71@6.06*, 4,526.27@2.91] | 4,682.87@4.11* [4,644.31@3.94*, 4,719.94@4.91*] |

## B. Thread scaling

The 16- and 32-thread rows reuse identical measurements from A. Speedup is the ratio of the one-thread median to the row median at that N, not a matched-load comparison.

| N | Pinned threads | Prove ms | Speedup vs. one thread |
| --- | --- | --- | --- |
| 128 | 1 | 1,150.12@2.33 [1,132.01@2.36, 1,155.68@2.33] | 1.00× |
| 128 | 2 | 640.44@2.28 [630.53@2.28, 681.38@2.30] | 1.80× |
| 128 | 4 | 401.47@2.26 [388.74@2.26, 413.48@2.26] | 2.86× |
| 128 | 8 | 279.52@2.24 [272.00@2.24, 283.08@2.24] | 4.11× |
| 128 | 16 | 296.51@2.73 [209.18@2.79, 314.96@2.79] | 3.88× |
| 128 | 32 | 199.69@2.50 [195.98@2.55, 228.90@2.50] | 5.76× |
| 512 | 1 | 5,274.40@2.14 [5,167.31@2.15, 5,649.63@2.22] | 1.00× |
| 512 | 2 | 2,795.54@2.35 [2,788.75@2.37, 2,949.32@2.42] | 1.89× |
| 512 | 4 | 1,639.80@2.47 [1,621.35@2.67, 1,669.71@2.62] | 3.22× |
| 512 | 8 | 1,033.67@2.57 [1,026.60@2.60, 1,052.85@2.60] | 5.10× |
| 512 | 16 | 954.39@3.61* [740.69@2.44, 1,008.20@3.61*] | 5.53× |
| 512 | 32 | 668.90@2.38 [664.64@4.99*, 672.18@2.38] | 7.89× |
| 2,048 | 1 | 23,667.65@2.46 [23,521.62@1.52, 24,288.58@2.70] | 1.00× |
| 2,048 | 2 | 12,472.30@2.39 [12,404.61@2.52, 12,872.85@2.71] | 1.90× |
| 2,048 | 4 | 7,045.28@4.01* [6,915.96@3.84*, 7,141.39@3.94*] | 3.36× |
| 2,048 | 8 | 4,352.71@2.92 [4,339.87@3.85*, 4,399.34@3.41*] | 5.44× |
| 2,048 | 16 | 2,848.14@4.59* [2,734.98@5.52*, 2,993.13@2.98] | 8.31× |
| 2,048 | 32 | 2,570.45@2.68 [2,547.71@2.80, 2,633.33@2.78] | 9.21× |

## C. Concurrent proofs

Each wave released all ready processes from a start barrier. Throughput is `P × N / (last prove completion − first prove start)` per wave, not an average of the workers’ individual rates. Latency statistics pool individual proofs across the five retained waves; for an even-sized pool the median is the mean of the two middle latencies, and its load field spans their two loads. The two memory columns report wave statistics: max sampled simultaneous process RSS sum (20 ms polling; can miss spikes and double-count shared pages) and the sum of individual post-prove process high-water marks (not necessarily simultaneous). Neither is dedicated physical RAM or bandwidth.

| N | Total threads | Processes × threads | Signatures/s | Per-proof ms | Sampled total peak RSS GiB | Sum of post-prove peaks GiB |
| --- | --- | --- | --- | --- | --- | --- |
| 128 | 32 | 1 × 32 | 654@2.34 [612@2.34, 668@2.34] | 195.68@2.34 [191.51@2.34, 209.21@2.34] | 1.82 [1.82, 1.84] | 1.82 [1.82, 1.83] |
| 128 | 32 | 2 × 16 | 770@2.48 [765@2.48, 776@2.48] | 328.97@2.48 [313.50@2.48, 334.40@2.48] | 3.33 [3.33, 3.35] | 3.33 [3.33, 3.34] |
| 128 | 32 | 4 × 8 | 584@4.14* [580@2.50, 829@2.50] | 790.44@2.50–4.14* [527.13@2.50, 882.90@2.50] | 6.31 [6.20, 6.39] | 6.30 [6.20, 6.38] |
| 128 | 32 | 8 × 4 | 881@6.17* [858@3.92*, 898@6.17*] | 1,127.51@6.17* [1,071.95@6.17*, 1,192.78@3.92*] | 12.12 [12.12, 12.13] | 12.12 [12.11, 12.13] |
| 128 | 32 | 16 × 2 | 717@12.77* [708@9.70*, 721@11.65*] | 2,041.93@9.70*–12.77* [1,888.89@12.77*, 2,893.45@9.70*] | 23.86 [23.85, 23.89] | 23.85 [23.84, 23.88] |
| 128 | 16 | 1 × 16 | 426@3.06* [410@3.06*, 629@3.06*] | 300.14@3.06* [203.38@3.06*, 312.25@3.06*] | 1.68 [1.67, 1.68] | 1.68 [1.67, 1.68] |
| 128 | 16 | 2 × 8 | 782@2.83 [767@2.83, 805@2.83] | 316.61@2.83 [306.76@2.83, 333.88@2.83] | 3.19 [3.18, 3.20] | 3.19 [3.18, 3.19] |
| 128 | 16 | 4 × 4 | 826@3.08* [817@3.08*, 840@3.08*] | 602.35@3.08* [544.92@3.32*, 626.94@3.08*] | 6.18 [6.17, 6.18] | 6.17 [6.16, 6.18] |
| 128 | 16 | 8 × 2 | 825@3.37* [816@2.80, 844@3.37*] | 1,162.91@3.37* [1,097.56@3.37*, 1,254.51@2.80] | 11.98 [11.98, 11.99] | 11.98 [11.98, 11.99] |
| 128 | 16 | 16 × 1 | 775@5.33* [770@6.34*, 788@4.14*] | 2,246.35@2.93–4.14* [2,154.97@4.14*, 2,660.05@6.34*] | 23.33 [23.33, 23.34] | 23.33 [23.33, 23.34] |
| 512 | 32 | 1 × 32 | 788@2.69 [779@2.75, 789@2.69] | 649.77@2.69 [648.93@2.69, 657.38@2.75] | 5.93 [5.91, 5.94] | 5.93 [5.91, 5.93] |
| 512 | 32 | 2 × 16 | 898@5.38* [890@2.72, 902@2.72] | 1,135.53@2.72 [1,108.42@2.72, 1,149.98@2.72] | 11.53 [11.53, 11.54] | 11.52 [11.52, 11.54] |
| 512 | 32 | 4 × 8 | 973@5.26* [952@7.64*, 986@5.26*] | 2,075.70@5.26* [1,989.70@5.26*, 2,152.16@7.64*] | 22.37 [22.36, 22.37] | 22.36 [22.36, 22.37] |
| 512 | 32 | 8 × 4 | 897@5.08* [889@7.47*, 945@3.21*] | 4,128.41@3.52*–9.60* [3,867.81@3.21*, 4,606.85@7.47*] | 44.36 [44.30, 44.41] | 44.35 [44.30, 44.40] |
| 512 | 32 | 16 × 2 | not yet measured — memory guard | — | — | — |
| 512 | 16 | 1 × 16 | 583@4.06* [490@4.06*, 742@2.84] | 877.62@4.06* [689.69@2.84, 1,043.97@4.06*] | 5.80 [5.79, 5.80] | 5.79 [5.78, 5.80] |
| 512 | 16 | 2 × 8 | not yet measured — budget | — | — | — |
| 512 | 16 | 4 × 4 | not yet measured — budget | — | — | — |
| 512 | 16 | 8 × 2 | not yet measured — budget | — | — | — |
| 512 | 16 | 16 × 1 | not yet measured — budget | — | — | — |

At N=128, the best SMT median (881 signatures/s for 8 × 4) was just 7% above the best one-thread-per-core median (826 for 4 × 4), at a different background load; the layouts are not interchangeable latency choices (1.128 s vs. 0.602 s per proof, loads in the table). At N=512 with one process, SMT increased the median from 583 to 788 signatures/s, but the one-thread-per-core range was wide. At N=512 with SMT, going from four to eight processes roughly doubled per-proof latency and combined RSS without improving aggregate throughput. No 32-physical-core machine was tested.

## D. Recursion

Experimental, 32 pinned threads, rate 1. Child proofs were generated and verified beforehand; child file loading and decode were outside the timed merge. First-level children cover disjoint groups of 128 signatures. The second-level root merges two disjoint 16-leaf parents. Peak RSS is in decimal GB, median [min, max].

| Level | Fan-in | Signatures | Merge ms | Verify ms | Peak RSS GB | Proof bytes |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 2 | 256 | 132.40@277.17* [119.65@277.17*, 137.72@298.51*] | 11.72@298.51* [11.40@277.17*, 14.52@298.51*] | 1.04 [1.03, 1.05] | 277,472 |
| 1 | 4 | 512 | 218.09@258.90* [208.07@277.17*, 221.74@258.90*] | 12.63@277.17* [11.77@258.90*, 13.59@277.17*] | 1.73 [1.73, 1.74] | 286,208 |
| 1 | 8 | 1,024 | 390.94@258.90* [376.86@286.86*, 412.22@258.90*] | 12.27@286.86* [12.01@286.86*, 12.53@286.86*] | 3.12 [3.11, 3.12] | 299,568 |
| 1 | 16 | 2,048 | 723.04@320.42* [711.14@320.42*, 752.31@317.82*] | 12.73@320.42* [12.31@317.82*, 13.12@320.42*] | 5.74 [5.73, 5.74] | 309,744 |
| 2 | 2 | 4,096 | 185.08@311.03* [182.37@311.03*, 189.80@311.03*] | 12.25@311.03* [12.16@311.03*, 13.12@311.03*] | 1.34 [1.33, 1.34] | 261,968 |

**Modeled latency for equivalent coverage.** For k leaves, use the fastest of the measured C/128/32 wave layouts that fit k, running serial waves, then serial merges using the D medians. Multiply/add component medians, not sample-wise latencies; no setup, I/O, merge/leaf overlap, or cross-host scheduling. C workers measured identical 128-signature inputs, whereas the D tree requires disjoint leaves. The model mixes different loads and is not a timed end-to-end run.

| Coverage | Leaves | Fastest measured wave layout for this model | Wave ms | Merge component ms | Modeled total ms | Direct leaf median ms |
| --- | --- | --- | --- | --- | --- | --- |
| 256 | 2 | 1 wave(s) of 2 × 16 | 332.55@2.48 | 132.40@277.17* | 464.95 | 353.68@5.10* |
| 512 | 4 | 2 wave(s) of 2 × 16 | 332.55@2.48 | 218.09@258.90* | 883.20 | 668.90@2.38 |
| 1,024 | 8 | 1 wave(s) of 8 × 4 | 1,161.78@6.17* | 390.94@258.90* | 1,552.72 | 1,319.82@5.40* |
| 2,048 | 16 | 2 wave(s) of 8 × 4 | 1,161.78@6.17* | 723.04@320.42* | 3,046.60 | 2,570.45@2.68 |
| 4,096 | 32 | 4 wave(s) of 8 × 4 | 1,161.78@6.17* | 723.04@320.42* + 723.04@320.42* + 185.08@311.03* | 6,278.29 | 4,921.96@10.68* |

The direct leaf is faster in each modeled case; at 4,096 the model adds about **28% latency** relative to the measured direct leaf (component loads above). The root's smaller proof and lower peak RSS apply to the final stage; they do not describe the cost of generating its children. Given the unmatched loads, this does not rule out a faster recursive schedule or a different outcome on a quieter box.

## E. Inverse rate

N=512, experimental, 32 threads. Rate 1 reuses A; rates 2–4 ran in round 3.

| Log inverse rate | Prove ms | Verify ms | Proof bytes | Peak RSS GB |
| --- | --- | --- | --- | --- |
| 1 | 668.90@2.38 [664.64@4.99*, 672.18@2.38] | 8.16@4.99* [7.95@4.99*, 8.35@4.99*] | 312,496 | 6.14 [6.14, 6.15] |
| 2 | 944.28@203.05* [935.06@220.46*, 983.19@203.05*] | 7.38@220.46* [7.36@203.05*, 8.19@203.05*] | 220,872 | 7.99 [7.94, 8.00] |
| 3 | 1,174.91@190.71* [1,119.65@175.84*, 1,200.41@175.84*] | 7.41@175.84* [7.06@190.71*, 8.22@165.84*] | 186,920 | 5.76 [5.76, 5.77] |
| 4 | 1,778.87@151.05* [1,746.42@166.98*, 1,821.53@163.94*] | 7.21@151.05* [6.95@151.05*, 7.82@163.94*] | 169,080 | 9.82 [9.81, 9.83] |

Rate 4 shrinks the proof by **45.9%** relative to rate 1. Within round 3, higher rates traded smaller proofs for longer proving; the rate-1 timing comparison is cross-round. Verify time and RSS did not vary monotonically.

## F. Verification detail

Proof verification used one pinned CPU; the native all-core case used 32 scoped threads on both siblings of all 16 cores, including launch/join time. The cold measurement starts after reading both files and decoding claims, and includes an explicit first guest compilation, proof decode and verify. The warm claim-hashing measurement replays the same claim-list Keccak hashes on the same byte preimages; “rest” is the paired subtraction from warm total, not a separately instrumented verifier phase.

| N | Cold guest ms | Cold guest + proof decode/verify ms | Warm total ms | Claim hashing ms | Warm residual ms | Native 1 thread ms | Native 1 thread µs/signature | Native 32 threads ms | Native 32 threads µs/signature |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 128 | 484.961@286.28* [481.961@286.28*, 559.788@286.28*] | 492.893@286.28* [489.844@286.28*, 567.638@286.28*] | 7.189@286.28* [6.820@286.28*, 7.290@286.28*] | 0.019@286.28* [0.018@286.28*, 0.026@286.28*] | 7.170@286.28* [6.801@286.28*, 7.272@286.28*] | 13.498@286.28* [13.304@286.28*, 14.136@286.28*] | 105.453@286.28* [103.941@286.28*, 110.440@286.28*] | 2.256@286.28* [1.775@286.28*, 15.671@286.28*] | 17.623@286.28* [13.865@286.28*, 122.429@286.28*] |
| 4,096 | 460.580@256.11* [455.872@256.11*, 686.507@236.00*] | 471.601@256.11* [464.564@256.11*, 698.905@236.00*] | 8.068@256.11* [7.576@256.11*, 12.151@236.00*] | 0.507@256.11* [0.495@256.11*, 0.698@236.00*] | 7.573@256.11* [7.080@256.11*, 11.453@236.00*] | 428.727@236.00* [427.119@236.00*, 437.475@236.00*] | 104.670@236.00* [104.277@236.00*, 106.805@236.00*] | 29.651@236.00* [28.149@236.00*, 47.912@236.00*] | 7.239@236.00* [6.872@236.00*, 11.697@236.00*] |

At 128, native-to-warm-proof median ratios were **1.88×** (one thread) and **0.31×** (all cores); below 1× means native won.

At 4,096, native-to-warm-proof median ratios were **53.14×** (one thread) and **3.68×** (all cores); below 1× means native won.

**Crossover.** 128 is the smallest *measured* count where the warm proof wins on one thread; no smaller count was tested against native verification. The all-core comparison switches winner between 128 and 4,096; no intermediate native points were measured. With a fresh verifier process, the cold path loses to both native layouts at both measured counts. At 4,096, claims hashing is only about 6% of warm verification by the ratio of medians.

## G. Stable prover

32 threads, rate 1. Experimental timings reuse A; stable timings come from the much higher-load round 3. Identical proof sizes do not imply identical serialized proofs.

| N | Prover | Prove ms | Verify ms | Peak RSS GB | Proof bytes |
| --- | --- | --- | --- | --- | --- |
| 128 | experimental | 199.69@2.50 [195.98@2.55, 228.90@2.50] | 8.22@2.55 [7.99@2.55, 8.50@2.55] | 1.72 [1.72, 1.75] | 289,888 |
| 128 | stable | 412.48@184.67* [399.38@184.67*, 420.46@200.05*] | 8.03@184.67* [7.91@200.05*, 8.80@200.05*] | 1.86 [1.84, 1.87] | 289,888 |
| 512 | experimental | 668.90@2.38 [664.64@4.99*, 672.18@2.38] | 8.16@4.99* [7.95@4.99*, 8.35@4.99*] | 6.14 [6.14, 6.15] | 312,496 |
| 512 | stable | 1,474.73@274.34* [1,453.11@233.55*, 1,524.81@274.34*] | 8.29@233.55* [7.99@254.62*, 11.05@274.34*] | 6.58 [6.56, 6.61] | 312,496 |

Stable was about 2.1–2.2× slower in these samples, not a controlled estimate of the prover gap.

## What could not be measured

- The first x86_64 build exited 101 under Rust 1.96.0 with `error[E0658]: use of unstable library feature isolate_most_least_significant_one` at `crates/stable_prover/primitives/src/bit_fold.rs:41:33` (`v.isolate_lowest_one()`). The environment fix was to install and select `stable` (1.100.1); the pinned leanVM library was not edited.
- Both successful rounds reached their wall budgets (exit 75): round 1 ran approximately 11:33–12:10 PST, and round 2 12:11–12:41 PST. A and B are complete through N=4,096; N=8,192 was deferred for budget, not observed to hit the VM limit. No measured A size failed.
- In C, N=512 with SMT at 16 × 2 never launched: about 87.4 GiB `MemAvailable` was below the preflight requirement of about 113.7 GiB (including safety headroom for the live node). This is not an observed OOM or a measured peak. N=512 on one thread per core at 2 × 8 started a warm-up but hit the wall budget; 4 × 4, 8 × 2 and 16 × 1 did not start. No result is inferred for any of these cases.
- No end-to-end recursive schedule, matched-load repeat of round 3, exact native/proof crossover, hardware counters, or multi-host scaling test was measured. The copied data contain 463 JSONL records: 385 retained sample/wave records, 77 warm-ups and one memory-preflight failure.
