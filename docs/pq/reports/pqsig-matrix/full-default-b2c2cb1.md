# pqsig-matrix

arch=x86_64 os=linux build_mode=default+rocm rustflags="" compile_time_target_features=[avx2=off avx512f=off sha=off neon=off sha2=off sha3=off aes=off] signer_threads=28 rustc="rustc 1.100.1 (20ddd0171 2026-11-25)" quick=false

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
| secp256k1 | secp256k1 0.30.0 (recover) | gas anchor | 33 | 65 | 11.6 | 15.1 | 21.4 | 22.5 | 29.7 | 3000 | 83498/194036/87899 |
| SLH-DSA-SHA2-128s | fips205 0.5.0 | standard | 32 | 7856 | 26364.5 | 201577.1 | 209417.2 | 192.3 | 197.6 | 25637 | 50/223/10406 |
| SLH-DSA-SHA2-128s | slh-dsa 0.2.0 | standard | 32 | 7856 | 14763.8 | 113174.4 | 116748.2 | 109.7 | 114.0 | 14621 | 68/300/18187 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (1T) | standard | 32 | 7856 | 397.3 | 13893.6 | 15792.9 | 23.5 | 27.9 | 3138 | 2487/300/84346 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (FastPool 28T) | standard | 32 | 7856 | 394.0 | 1066.7 | 1796.6 | 23.3 | 26.3 | 3102 | 2483/2732/85514 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (FastPool 28T + cached top) | standard | 32 | 7856 | 871.5 | 937.8 | 2056.9 | 23.7 | 26.9 | 3158 | 1127/2804/83878 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (FastPool 28T + cache d=2) | standard | 32 | 7856 | 76684.8 | 862.7 | 1650.2 | 23.4 | 26.7 | 3120 | 50/3379/84885 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU) | standard | 32 | 7856 | 398.1 | 591.9 | 2775.0 | 24.2 | 28.4 | 3231 | 2384/4462/81935 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU + cached top) | standard | 32 | 7856 | 1004.3 | 525.4 | 609.8 | 24.2 | 27.1 | 3226 | 707/5669/82296 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU + cache d=2) | standard | 32 | 7856 | 79567.7 | 506.4 | 2342.0 | 23.1 | 27.2 | 3076 | 50/5251/85887 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU, batch=16, per sig) | standard | 32 | 7856 | 372.5 | 497.5 | 638.8 | 23.8 | 29.2 | 3178 | 2618/372/82792 |
| SLH-DSA-SHA2-128s | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 7856 | 15138.6 | 115003.8 | 119625.4 | 164.0 | 173.4 | 21862 | 67/300/12136 |
| SLH-DSA-SHA2-128f | fips205 0.5.0 | standard | 32 | 17088 | 420.3 | 9703.9 | 9839.2 | 562.4 | 579.3 | 74975 | 2379/310/3557 |
| SLH-DSA-SHA2-128f | slh-dsa 0.2.0 | standard | 32 | 17088 | 232.0 | 5455.1 | 5864.3 | 345.4 | 362.3 | 46048 | 4304/549/5775 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (1T) | standard | 32 | 17088 | 162.5 | 779.2 | 804.3 | 67.7 | 77.2 | 9031 | 5742/3845/29354 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (FastPool 28T) | standard | 32 | 17088 | 163.0 | 79.5 | 518.0 | 67.5 | 74.8 | 9003 | 5766/22328/29428 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (FastPool 28T + cache d=5) | standard | 32 | 17088 | 12317.6 | 74.1 | 466.6 | 67.9 | 82.1 | 9053 | 82/25863/29183 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU) | standard | 32 | 17088 | 163.3 | 78.0 | 144.8 | 65.0 | 70.7 | 8662 | 5762/37633/30542 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU + cache d=2) | standard | 32 | 17088 | 266.1 | 76.4 | 154.3 | 69.7 | 85.6 | 9293 | 3496/38155/28349 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU, batch=16, per sig) | standard | 32 | 17088 | 162.2 | 42.0 | 69.1 | 65.1 | 69.0 | 8685 | 5797/4357/30620 |
| SLH-DSA-SHA2-128f | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 17088 | 211.7 | 4960.1 | 5184.0 | 411.0 | 503.7 | 54801 | 4718/604/4817 |
| SLH-DSA-SHAKE-128s | fips205 0.5.0 | standard | 32 | 7856 | 131943.4 | 1015801.5 | 1045039.3 | 1031.1 | 1112.6 | 137473 | 50/45/1923 |
| SLH-DSA-SHAKE-128s | slh-dsa 0.2.0 | standard | 32 | 7856 | 75085.9 | 563778.5 | 583288.6 | 536.1 | 770.1 | 71472 | 50/80/3638 |
| SLH-DSA-SHAKE-128s | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 7856 | 27309.5 | 210338.9 | 217838.1 | 258.7 | 367.8 | 34485 | 50/215/7618 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (1T) | standard | 32 | 7856 | 1159.9 | 51355.1 | 53185.8 | 69.4 | 73.0 | 9255 | 836/300/28708 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (FastPool 28T) | standard | 32 | 7856 | 1147.7 | 3572.4 | 4720.8 | 71.5 | 79.7 | 9532 | 840/812/27784 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (FastPool 28T + cached top) | standard | 32 | 7856 | 1881.1 | 2948.1 | 3914.4 | 63.7 | 68.4 | 8490 | 527/990/31237 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (FastPool 28T + cache d=2) | standard | 32 | 7856 | 226992.3 | 2667.9 | 3835.9 | 68.3 | 77.2 | 9104 | 50/1061/29044 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU) | standard | 32 | 7856 | 1128.0 | 1878.7 | 2149.3 | 65.2 | 72.9 | 8696 | 873/1561/30484 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU + cached top) | standard | 32 | 7856 | 2190.3 | 1642.6 | 2117.6 | 66.3 | 83.2 | 8842 | 394/1797/29784 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU + cache d=2) | standard | 32 | 7856 | 236759.7 | 1562.1 | 3980.0 | 68.0 | 79.8 | 9071 | 50/1836/29241 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (ROCm GPU + 24T CPU, batch=16, per sig) | standard | 32 | 7856 | 1122.4 | 1677.1 | 1727.5 | 70.6 | 83.6 | 9410 | 862/300/28099 |
| SLH-DSA-SHAKE-128f | fips205 0.5.0 | standard | 32 | 17088 | 2086.4 | 48754.0 | 52155.7 | 2800.2 | 3080.6 | 373328 | 480/300/1000 |
| SLH-DSA-SHAKE-128f | slh-dsa 0.2.0 | standard | 32 | 17088 | 1157.6 | 27235.1 | 27963.2 | 1627.1 | 2191.4 | 216925 | 863/300/1215 |
| SLH-DSA-SHAKE-128f | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 17088 | 432.5 | 9958.6 | 10317.8 | 702.9 | 737.1 | 93712 | 2315/301/2839 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (1T) | standard | 32 | 17088 | 200.5 | 2519.3 | 2564.8 | 184.6 | 203.9 | 24616 | 4802/1191/10783 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (FastPool 28T) | standard | 32 | 17088 | 202.8 | 205.8 | 689.4 | 175.9 | 192.0 | 23445 | 4717/10549/11316 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (FastPool 28T + cache d=5) | standard | 32 | 17088 | 31293.0 | 198.1 | 736.7 | 181.7 | 195.4 | 24218 | 50/10469/10968 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU) | standard | 32 | 17088 | 200.1 | 178.5 | 260.7 | 177.5 | 187.1 | 23668 | 4783/16582/11234 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU + cache d=2) | standard | 32 | 17088 | 504.1 | 176.0 | 209.1 | 180.5 | 194.5 | 24060 | 1620/16835/11055 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (ROCm GPU + 16T CPU, batch=16, per sig) | standard | 32 | 17088 | 198.7 | 129.5 | 157.2 | 178.5 | 190.9 | 23795 | 4849/1437/11164 |

Verify gas = 3000 × verify p50 / secp256k1 recover p50 (22.50 µs). Multi-threaded and GPU rows report wall-clock latency using all listed threads, not per-core cost. GPU and batch rows time signing only; their verify columns use mach205's CPU single-signature verifier (1T).

## Distinct-key batch verify (mach205)

| Scheme | Implementation | Batch | Verify p50 µs/sig | Verify p99 µs/sig | Throughput k sig/s (p50) | n |
|---|---|---:|---:|---:|---:|---:|
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 CPU verify_batch (28T) | 64 | 1.917 | 21.137 | 521.7 | 12460 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 64 | 1.919 | 35.170 | 521.0 | 9499 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 CPU verify_batch (28T) | 256 | 1.908 | 11.812 | 524.1 | 2905 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 256 | 1.959 | 11.859 | 510.4 | 2658 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 CPU verify_batch (28T) | 64 | 5.622 | 25.549 | 177.9 | 5063 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 64 | 5.721 | 29.254 | 174.8 | 4832 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 CPU verify_batch (28T) | 256 | 5.731 | 12.228 | 174.5 | 1210 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 256 | 5.671 | 12.038 | 176.3 | 1286 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 CPU verify_batch_shake (28T) | 64 | 5.229 | 25.975 | 191.2 | 5385 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 64 | 5.208 | 20.390 | 192.0 | 5490 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 CPU verify_batch_shake (28T) | 256 | 4.058 | 11.978 | 246.5 | 1707 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 256 | 4.062 | 12.239 | 246.2 | 1644 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 CPU verify_batch_shake (28T) | 64 | 14.123 | 41.155 | 70.8 | 2041 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 64 | 14.361 | 18.691 | 69.6 | 2175 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 CPU verify_batch_shake (28T) | 256 | 11.614 | 17.397 | 86.1 | 1000 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 ROCm RocmVerifyEngine (GPU + 28T CPU) | 256 | 11.551 | 17.090 | 86.6 | 1000 |

Each call verifies `Batch` signatures under distinct keys and messages (empty context) and checks every verdict; µs/sig = call wall-clock / Batch. Setup also checks that one tampered signature is rejected.

CSV written to results/pqsig-x86_64-default-b2c2cb1.csv
Batch-verify CSV written to results/pqsig-x86_64-default-b2c2cb1-batch-verify.csv
