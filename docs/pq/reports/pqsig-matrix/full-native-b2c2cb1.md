# pqsig-matrix

arch=x86_64 os=linux build_mode=native+rocm rustflags="-C target-cpu=native" compile_time_target_features=[avx2=on avx512f=on sha=on neon=off sha2=off sha3=off aes=on] signer_threads=28 rustc="rustc 1.100.1 (20ddd0171 2026-11-25)" quick=false

## Cross-verification (raw public key bytes, empty context, pure mode)

#### Interop: SLH-DSA-SHA2-128s (reference wire format: FIPS 205)

| signer \ verifier | #1 | #2 | #3 | #4 | #5 | #6 | #7 | #8 | #9 | #10 | #11 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| #1 fips205 0.5.0 [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #2 slh-dsa 0.2.0 [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #3 mach205 b2c2cb1 (1T) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #4 mach205 b2c2cb1 (FastPool 28T) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #5 mach205 b2c2cb1 (FastPool 28T + cached top) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #6 mach205 b2c2cb1 (FastPool 28T + cache d=2) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #7 mach205 b2c2cb1 (ROCm GPU + 24T CPU) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #8 mach205 b2c2cb1 (ROCm GPU + 24T CPU + cached top) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #9 mach205 b2c2cb1 (ROCm GPU + 24T CPU + cache d=2) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #10 mach205 b2c2cb1 (ROCm GPU + 24T CPU, batch=16, per sig) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #11 pqcrypto-sphincsplus 0.7.2 [SPHINCS+ r3.1 simple] | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: SLH-DSA-SHA2-128f (reference wire format: FIPS 205)

| signer \ verifier | #1 | #2 | #3 | #4 | #5 | #6 | #7 | #8 | #9 |
|---|---|---|---|---|---|---|---|---|---|
| #1 fips205 0.5.0 [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #2 slh-dsa 0.2.0 [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #3 mach205 b2c2cb1 (1T) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #4 mach205 b2c2cb1 (FastPool 28T) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #5 mach205 b2c2cb1 (FastPool 28T + cache d=5) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #6 mach205 b2c2cb1 (ROCm GPU + 16T CPU) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #7 mach205 b2c2cb1 (ROCm GPU + 16T CPU + cache d=2) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #8 mach205 b2c2cb1 (ROCm GPU + 16T CPU, batch=16, per sig) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #9 pqcrypto-sphincsplus 0.7.2 [SPHINCS+ r3.1 simple] | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: SLH-DSA-SHAKE-128s (reference wire format: FIPS 205)

| signer \ verifier | #1 | #2 | #3 | #4 | #5 | #6 | #7 | #8 | #9 | #10 | #11 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| #1 fips205 0.5.0 [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #2 slh-dsa 0.2.0 [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #3 pqcrypto-sphincsplus 0.7.2 [SPHINCS+ r3.1 simple] | ✗ | ✗ | ok | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ |
| #4 mach205 b2c2cb1 (1T) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #5 mach205 b2c2cb1 (FastPool 28T) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #6 mach205 b2c2cb1 (FastPool 28T + cached top) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #7 mach205 b2c2cb1 (FastPool 28T + cache d=2) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #8 mach205 b2c2cb1 (ROCm GPU + 24T CPU) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #9 mach205 b2c2cb1 (ROCm GPU + 24T CPU + cached top) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #10 mach205 b2c2cb1 (ROCm GPU + 24T CPU + cache d=2) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #11 mach205 b2c2cb1 (ROCm GPU + 24T CPU, batch=16, per sig) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: SLH-DSA-SHAKE-128f (reference wire format: FIPS 205)

| signer \ verifier | #1 | #2 | #3 | #4 | #5 | #6 | #7 | #8 | #9 |
|---|---|---|---|---|---|---|---|---|---|
| #1 fips205 0.5.0 [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok |
| #2 slh-dsa 0.2.0 [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok |
| #3 pqcrypto-sphincsplus 0.7.2 [SPHINCS+ r3.1 simple] | ✗ | ✗ | ok | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ |
| #4 mach205 b2c2cb1 (1T) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok |
| #5 mach205 b2c2cb1 (FastPool 28T) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok |
| #6 mach205 b2c2cb1 (FastPool 28T + cache d=5) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok |
| #7 mach205 b2c2cb1 (ROCm GPU + 16T CPU) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok |
| #8 mach205 b2c2cb1 (ROCm GPU + 16T CPU + cache d=2) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok |
| #9 mach205 b2c2cb1 (ROCm GPU + 16T CPU, batch=16, per sig) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees
## Timing

| Scheme | Implementation | Status | PK B | Sig B | Keygen p50 µs | Sign p50 µs | Sign p99 µs | Verify p50 µs | Verify p99 µs | Verify gas | n (kg/sign/vfy) |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| secp256k1 | secp256k1 0.30.0 (recover) | gas anchor | 33 | 65 | 11.6 | 15.1 | 17.6 | 22.3 | 25.0 | 3000 | 85222/197157/89208 |
| SLH-DSA-SHA2-128s | fips205 0.5.0 | standard | 32 | 7856 | 25403.0 | 197021.0 | 204399.4 | 198.5 | 205.9 | 26693 | 50/229/10045 |
| SLH-DSA-SHA2-128s | slh-dsa 0.2.0 | standard | 32 | 7856 | 16168.7 | 129989.0 | 132427.9 | 123.2 | 128.8 | 16563 | 62/300/16205 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (1T) | standard | 32 | 7856 | 409.1 | 13905.3 | 14121.4 | 23.4 | 27.7 | 3148 | 2348/300/84580 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (FastPool 28T) | standard | 32 | 7856 | 390.1 | 1093.3 | 2049.7 | 23.0 | 26.0 | 3092 | 2448/2514/86417 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (FastPool 28T + cached top) | standard | 32 | 7856 | 877.9 | 959.7 | 1843.3 | 23.7 | 27.9 | 3193 | 1132/2923/83609 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (FastPool 28T + cache d=2) | standard | 32 | 7856 | 80028.3 | 856.6 | 1789.5 | 23.2 | 27.0 | 3125 | 50/3174/85507 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU) | standard | 32 | 7856 | 381.4 | 590.5 | 2751.6 | 23.8 | 29.1 | 3197 | 2530/4298/83166 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU + cached top) | standard | 32 | 7856 | 1379.0 | 533.4 | 1286.5 | 23.9 | 27.1 | 3210 | 544/5400/83115 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU + cache d=2) | standard | 32 | 7856 | 82001.4 | 513.6 | 2540.5 | 23.1 | 27.8 | 3112 | 50/5058/85633 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU, batch=16, per sig) | standard | 32 | 7856 | 377.9 | 491.5 | 541.2 | 23.4 | 28.8 | 3141 | 2575/377/84503 |
| SLH-DSA-SHA2-128s | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 7856 | 15474.9 | 117607.1 | 122758.5 | 160.4 | 176.2 | 21573 | 65/300/12425 |
| SLH-DSA-SHA2-128f | fips205 0.5.0 | standard | 32 | 17088 | 392.6 | 9384.2 | 9681.3 | 577.1 | 594.0 | 77599 | 2542/320/3467 |
| SLH-DSA-SHA2-128f | slh-dsa 0.2.0 | standard | 32 | 17088 | 254.3 | 6036.5 | 6843.1 | 390.6 | 399.7 | 52524 | 3928/494/5122 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (1T) | standard | 32 | 17088 | 160.1 | 776.4 | 817.1 | 67.7 | 71.7 | 9108 | 5965/3850/29433 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (FastPool 28T) | standard | 32 | 17088 | 163.2 | 76.9 | 609.2 | 66.6 | 73.1 | 8953 | 5721/16238/29835 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (FastPool 28T + cache d=5) | standard | 32 | 17088 | 12241.1 | 70.8 | 535.0 | 68.2 | 74.0 | 9170 | 83/21026/29209 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU) | standard | 32 | 17088 | 163.7 | 82.1 | 114.2 | 65.0 | 71.3 | 8737 | 5701/35758/30633 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU + cache d=2) | standard | 32 | 17088 | 263.9 | 77.3 | 150.5 | 69.5 | 73.1 | 9342 | 3550/37972/28687 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU, batch=16, per sig) | standard | 32 | 17088 | 162.1 | 41.1 | 51.4 | 64.4 | 69.5 | 8658 | 5718/4485/30935 |
| SLH-DSA-SHA2-128f | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 17088 | 211.3 | 5079.2 | 5248.3 | 409.2 | 424.4 | 55025 | 4722/591/4885 |
| SLH-DSA-SHAKE-128s | fips205 0.5.0 | standard | 32 | 7856 | 176443.9 | 1354765.5 | 1376048.7 | 1398.8 | 1441.2 | 188072 | 50/34/1427 |
| SLH-DSA-SHAKE-128s | slh-dsa 0.2.0 | standard | 32 | 7856 | 119861.3 | 921999.2 | 935573.0 | 870.0 | 888.0 | 116982 | 50/49/2301 |
| SLH-DSA-SHAKE-128s | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 7856 | 27997.0 | 214342.5 | 221928.1 | 257.2 | 269.6 | 34588 | 50/210/7771 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (1T) | standard | 32 | 7856 | 1095.6 | 46732.3 | 48963.0 | 71.4 | 83.9 | 9594 | 877/300/27772 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (FastPool 28T) | standard | 32 | 7856 | 1078.6 | 3298.1 | 4144.1 | 73.2 | 78.1 | 9847 | 901/893/27190 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (FastPool 28T + cached top) | standard | 32 | 7856 | 1833.7 | 2908.9 | 3771.5 | 65.7 | 74.4 | 8837 | 543/1014/30230 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (FastPool 28T + cache d=2) | standard | 32 | 7856 | 222735.7 | 2655.1 | 3826.3 | 70.2 | 79.7 | 9442 | 50/1067/28213 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU) | standard | 32 | 7856 | 1092.5 | 1889.4 | 2111.4 | 66.9 | 86.0 | 8990 | 877/1575/29707 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU + cached top) | standard | 32 | 7856 | 2086.4 | 1646.6 | 2469.0 | 68.0 | 71.6 | 9137 | 415/1791/29309 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU + cache d=2) | standard | 32 | 7856 | 226577.1 | 1542.6 | 3985.1 | 69.3 | 90.1 | 9312 | 50/1896/28579 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU, batch=16, per sig) | standard | 32 | 7856 | 1083.1 | 1654.3 | 1722.7 | 73.1 | 84.5 | 9828 | 882/300/27223 |
| SLH-DSA-SHAKE-128f | fips205 0.5.0 | standard | 32 | 17088 | 2797.3 | 65520.7 | 67898.8 | 3790.9 | 3845.4 | 509709 | 359/300/1000 |
| SLH-DSA-SHAKE-128f | slh-dsa 0.2.0 | standard | 32 | 17088 | 1874.6 | 43926.4 | 49585.1 | 2643.3 | 2703.4 | 355416 | 534/300/1000 |
| SLH-DSA-SHAKE-128f | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 17088 | 432.0 | 10235.5 | 10455.4 | 729.6 | 746.6 | 98097 | 2314/300/2740 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (1T) | standard | 32 | 17088 | 206.4 | 2282.0 | 2327.4 | 190.8 | 199.8 | 25649 | 4599/1314/10452 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (FastPool 28T) | standard | 32 | 17088 | 202.2 | 204.3 | 702.1 | 184.0 | 192.4 | 24744 | 4749/10486/10844 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (FastPool 28T + cache d=5) | standard | 32 | 17088 | 30933.5 | 198.6 | 711.1 | 190.7 | 209.2 | 25642 | 50/10414/10458 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU) | standard | 32 | 17088 | 189.7 | 177.8 | 215.2 | 184.3 | 190.5 | 24774 | 5007/16617/10826 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU + cache d=2) | standard | 32 | 17088 | 485.3 | 176.5 | 208.8 | 186.3 | 192.0 | 25048 | 1694/16784/10713 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU, batch=16, per sig) | standard | 32 | 17088 | 201.2 | 128.0 | 164.8 | 184.5 | 189.9 | 24806 | 4773/1455/10813 |

Verify gas = 3000 × verify p50 / secp256k1 recover p50 (22.31 µs). Multi-threaded and GPU rows report wall-clock latency using all listed threads, not per-core cost. GPU and batch rows time signing only; their verify columns use mach205's CPU single-signature verifier (1T).

## Distinct-key batch verify (mach205)

| Scheme | Implementation | Batch | Verify p50 µs/sig | Verify p99 µs/sig | Throughput k sig/s (p50) | n |
|---|---|---:|---:|---:|---:|---:|
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 CPU verify_batch (28T) | 64 | 1.809 | 39.795 | 552.6 | 8573 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 64 | 1.810 | 35.153 | 552.5 | 10737 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 CPU verify_batch (28T) | 256 | 1.954 | 10.939 | 511.9 | 3114 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 256 | 1.965 | 11.560 | 509.0 | 2748 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 CPU verify_batch (28T) | 64 | 5.352 | 20.647 | 186.8 | 5396 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 64 | 5.445 | 31.184 | 183.7 | 5006 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 CPU verify_batch (28T) | 256 | 5.746 | 12.129 | 174.0 | 1244 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 256 | 5.714 | 12.431 | 175.0 | 1230 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 CPU verify_batch_shake (28T) | 64 | 5.179 | 23.583 | 193.1 | 5435 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 64 | 5.243 | 30.695 | 190.7 | 5244 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 CPU verify_batch_shake (28T) | 256 | 3.788 | 7.843 | 264.0 | 1969 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 256 | 3.816 | 12.104 | 262.0 | 1730 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 CPU verify_batch_shake (28T) | 64 | 14.023 | 40.510 | 71.3 | 2103 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 64 | 14.210 | 47.694 | 70.4 | 1984 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 CPU verify_batch_shake (28T) | 256 | 10.791 | 17.578 | 92.7 | 1000 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 256 | 10.747 | 16.674 | 93.0 | 1000 |

Each call verifies `Batch` signatures under distinct keys and messages (empty context) and checks every verdict; µs/sig = call wall-clock / Batch. Setup also checks that one tampered signature is rejected.

CSV written to results/pqsig-x86_64-native-b2c2cb1.csv
Batch-verify CSV written to results/pqsig-x86_64-native-b2c2cb1-batch-verify.csv
