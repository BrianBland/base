# pqsig-matrix

arch=aarch64 os=macos build_mode=default+asm+metal rustflags="" compile_time_target_features=[avx2=off avx512f=off sha=off neon=on sha2=on sha3=on aes=on] signer_threads=14 rustc="rustc 1.97.0-nightly (f964de49b 2026-05-07)" quick=false

## Cross-verification (raw public key bytes, empty context, pure mode)

#### Interop: SLH-DSA-SHA2-128s (reference wire format: FIPS 205)

| signer \ verifier | #1 | #2 | #3 | #4 | #5 | #6 | #7 | #8 | #9 | #10 | #11 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| #1 fips205 0.5.0 [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #2 slh-dsa 0.2.0 [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #3 mach205 b2c2cb1 (1T) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #4 mach205 b2c2cb1 (FastPool 14T) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #5 mach205 b2c2cb1 (FastPool 14T + cached top) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #6 mach205 b2c2cb1 (FastPool 14T + cache d=2) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #7 mach205 b2c2cb1 (Metal GPU + 10T CPU) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #8 mach205 b2c2cb1 (Metal GPU + 10T CPU + cached top) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #9 mach205 b2c2cb1 (Metal GPU + 10T CPU + cache d=2) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #10 mach205 b2c2cb1 (Metal GPU + 10T CPU, batch=16, per sig) [FIPS 205] | ok | ok | ok | ok | ok | ok | ok | ok | ok | ok | ✗ |
| #11 pqcrypto-sphincsplus 0.7.2 [SPHINCS+ r3.1 simple] | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: SLH-DSA-SHA2-128f (reference wire format: FIPS 205)

| signer \ verifier | #1 | #2 | #3 | #4 | #5 | #6 |
|---|---|---|---|---|---|---|
| #1 fips205 0.5.0 [FIPS 205] | ok | ok | ok | ok | ok | ✗ |
| #2 slh-dsa 0.2.0 [FIPS 205] | ok | ok | ok | ok | ok | ✗ |
| #3 mach205 b2c2cb1 (1T) [FIPS 205] | ok | ok | ok | ok | ok | ✗ |
| #4 mach205 b2c2cb1 (FastPool 14T) [FIPS 205] | ok | ok | ok | ok | ok | ✗ |
| #5 mach205 b2c2cb1 (FastPool 14T + cache d=5) [FIPS 205] | ok | ok | ok | ok | ok | ✗ |
| #6 pqcrypto-sphincsplus 0.7.2 [SPHINCS+ r3.1 simple] | ✗ | ✗ | ✗ | ✗ | ✗ | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: SLH-DSA-SHAKE-128s (reference wire format: FIPS 205)

| signer \ verifier | #1 | #2 | #3 | #4 | #5 | #6 | #7 | #8 | #9 | #10 | #11 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| #1 fips205 0.5.0 [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #2 slh-dsa 0.2.0 [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #3 pqcrypto-sphincsplus 0.7.2 [SPHINCS+ r3.1 simple] | ✗ | ✗ | ok | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ |
| #4 mach205 b2c2cb1 (1T) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #5 mach205 b2c2cb1 (FastPool 14T) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #6 mach205 b2c2cb1 (FastPool 14T + cached top) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #7 mach205 b2c2cb1 (FastPool 14T + cache d=2) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #8 mach205 b2c2cb1 (Metal GPU + 10T CPU) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #9 mach205 b2c2cb1 (Metal GPU + 10T CPU + cached top) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #10 mach205 b2c2cb1 (Metal GPU + 10T CPU + cache d=2) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |
| #11 mach205 b2c2cb1 (Metal GPU + 10T CPU, batch=16, per sig) [FIPS 205] | ok | ok | ✗ | ok | ok | ok | ok | ok | ok | ok | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: SLH-DSA-SHAKE-128f (reference wire format: FIPS 205)

| signer \ verifier | #1 | #2 | #3 | #4 | #5 | #6 |
|---|---|---|---|---|---|---|
| #1 fips205 0.5.0 [FIPS 205] | ok | ok | ✗ | ok | ok | ok |
| #2 slh-dsa 0.2.0 [FIPS 205] | ok | ok | ✗ | ok | ok | ok |
| #3 pqcrypto-sphincsplus 0.7.2 [SPHINCS+ r3.1 simple] | ✗ | ✗ | ok | ✗ | ✗ | ✗ |
| #4 mach205 b2c2cb1 (1T) [FIPS 205] | ok | ok | ✗ | ok | ok | ok |
| #5 mach205 b2c2cb1 (FastPool 14T) [FIPS 205] | ok | ok | ✗ | ok | ok | ok |
| #6 mach205 b2c2cb1 (FastPool 14T + cache d=5) [FIPS 205] | ok | ok | ✗ | ok | ok | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: FAEST-128s (reference wire format: FAEST v2 (NIST additional signatures round 2))

| signer \ verifier | #1 | #2 |
|---|---|---|
| #1 faest 0.3.0 [FAEST v2 (NIST additional signatures round 2)] | ok | ok |
| #2 faest 0.3.0 (unpacked key) [FAEST v2 (NIST additional signatures round 2)] | ok | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: FAEST-128f (reference wire format: FAEST v2 (NIST additional signatures round 2))

| signer \ verifier | #1 | #2 |
|---|---|---|
| #1 faest 0.3.0 [FAEST v2 (NIST additional signatures round 2)] | ok | ok |
| #2 faest 0.3.0 (unpacked key) [FAEST v2 (NIST additional signatures round 2)] | ok | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: FAEST-EM-128s (reference wire format: FAEST v2 (NIST additional signatures round 2))

| signer \ verifier | #1 |
|---|---|
| #1 faest 0.3.0 [FAEST v2 (NIST additional signatures round 2)] | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees

#### Interop: FAEST-EM-128f (reference wire format: FAEST v2 (NIST additional signatures round 2))

| signer \ verifier | #1 |
|---|---|
| #1 faest 0.3.0 [FAEST v2 (NIST additional signatures round 2)] | ok |

ok = verifies; ✗ = rejected across different wire formats (expected); **FAIL** = same claimed format disagrees
## Timing

| Scheme | Implementation | Status | PK B | Sig B | Keygen p50 µs | Sign p50 µs | Sign p99 µs | Verify p50 µs | Verify p99 µs | Verify gas | n (kg/sign/vfy) |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| secp256k1 | secp256k1 0.30.0 (recover) | gas anchor | 33 | 65 | 9.1 | 13.3 | 16.8 | 15.7 | 19.9 | 3000 | 103770/218800/124396 |
| SLH-DSA-SHA2-128s | fips205 0.5.0 | standard | 32 | 7856 | 14635.4 | 121977.7 | 132091.0 | 123.3 | 146.5 | 23545 | 68/300/16077 |
| SLH-DSA-SHA2-128s | slh-dsa 0.2.0 | standard | 32 | 7856 | 11718.9 | 92325.7 | 125295.9 | 78.6 | 91.2 | 15015 | 83/300/25166 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (1T) | standard | 32 | 7856 | 870.3 | 34566.9 | 38253.2 | 37.7 | 100.1 | 7193 | 1144/300/48394 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (FastPool 14T) | standard | 32 | 7856 | 1400.6 | 6362.8 | 17627.2 | 37.2 | 58.5 | 7114 | 642/417/52471 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (FastPool 14T + cached top) | standard | 32 | 7856 | 1450.3 | 4174.6 | 6385.8 | 37.9 | 52.3 | 7233 | 669/730/51625 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (FastPool 14T + cache d=2) | standard | 32 | 7856 | 245529.5 | 2949.5 | 3915.8 | 36.5 | 41.8 | 6971 | 50/1015/54493 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (Metal GPU + 10T CPU) | standard | 32 | 7856 | 714.3 | 1036.9 | 2140.4 | 37.6 | 44.8 | 7177 | 1345/2752/52688 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (Metal GPU + 10T CPU + cached top) | standard | 32 | 7856 | 1297.4 | 898.7 | 1983.0 | 38.0 | 46.9 | 7249 | 758/3005/52130 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (Metal GPU + 10T CPU + cache d=2) | standard | 32 | 7856 | 281295.7 | 911.2 | 1399.3 | 35.8 | 45.5 | 6843 | 44/3294/54977 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 (Metal GPU + 10T CPU, batch=16, per sig) | standard | 32 | 7856 | 673.8 | 859.9 | 2003.2 | 40.2 | 72.5 | 7687 | 1412/300/47105 |
| SLH-DSA-SHA2-128s | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 7856 | 43709.8 | 315901.0 | 356245.6 | 323.7 | 383.0 | 61820 | 50/142/6109 |
| SLH-DSA-SHA2-128f | fips205 0.5.0 | standard | 32 | 17088 | 225.5 | 5800.2 | 6194.6 | 358.4 | 418.4 | 68448 | 4400/517/5539 |
| SLH-DSA-SHA2-128f | slh-dsa 0.2.0 | standard | 32 | 17088 | 169.4 | 3989.2 | 6278.0 | 254.1 | 1364.1 | 48523 | 5916/720/5986 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (1T) | standard | 32 | 17088 | 764.6 | 1715.6 | 3495.7 | 112.5 | 241.2 | 21493 | 876/1587/16815 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (FastPool 14T) | standard | 32 | 17088 | 322.0 | 644.8 | 1713.4 | 112.1 | 199.7 | 21405 | 3191/4223/17241 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 (FastPool 14T + cache d=5) | standard | 32 | 17088 | 73786.8 | 578.1 | 1830.1 | 110.8 | 129.8 | 21158 | 50/4561/17885 |
| SLH-DSA-SHA2-128f | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 17088 | 652.4 | 15202.4 | 18829.6 | 917.2 | 1011.7 | 175170 | 1512/300/2157 |
| SLH-DSA-SHAKE-128s | fips205 0.5.0 | standard | 32 | 7856 | 82296.6 | 653356.5 | 758321.0 | 665.2 | 1041.9 | 127037 | 50/69/2909 |
| SLH-DSA-SHAKE-128s | slh-dsa 0.2.0 | standard | 32 | 7856 | 42006.0 | 320188.4 | 492045.6 | 304.4 | 8955.4 | 58128 | 50/137/2633 |
| SLH-DSA-SHAKE-128s | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 7856 | 55416.1 | 368268.7 | 962045.7 | 352.2 | 563.9 | 67262 | 50/115/5531 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (1T) | standard | 32 | 7856 | 2372.8 | 118927.0 | 129742.8 | 131.4 | 159.5 | 25089 | 417/300/15119 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (FastPool 14T) | standard | 32 | 7856 | 2284.1 | 15645.0 | 57949.2 | 133.7 | 561.9 | 25535 | 414/300/12176 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (FastPool 14T + cached top) | standard | 32 | 7856 | 6553.0 | 19127.8 | 44512.4 | 117.5 | 181.3 | 22439 | 148/300/16621 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (FastPool 14T + cache d=2) | standard | 32 | 7856 | 1098974.6 | 11451.3 | 17781.9 | 124.8 | 174.9 | 23840 | 13/300/15732 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (Metal GPU + 10T CPU) | standard | 32 | 7856 | 2459.8 | 2987.2 | 12344.2 | 130.0 | 637.4 | 24819 | 392/831/11890 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (Metal GPU + 10T CPU + cached top) | standard | 32 | 7856 | 8537.2 | 4390.8 | 24263.4 | 138.0 | 465.2 | 26346 | 111/537/13001 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (Metal GPU + 10T CPU + cache d=2) | standard | 32 | 7856 | 1444285.6 | 2147.0 | 3504.3 | 139.1 | 208.2 | 26569 | 11/1352/13747 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 (Metal GPU + 10T CPU, batch=16, per sig) | standard | 32 | 7856 | 2650.2 | 2615.3 | 4197.8 | 147.6 | 239.1 | 28184 | 377/300/12794 |
| SLH-DSA-SHAKE-128f | fips205 0.5.0 | standard | 32 | 17088 | 1312.0 | 31046.6 | 38518.2 | 1785.5 | 2080.2 | 340975 | 751/300/1107 |
| SLH-DSA-SHAKE-128f | slh-dsa 0.2.0 | standard | 32 | 17088 | 649.6 | 15752.3 | 18976.6 | 909.8 | 1263.2 | 173746 | 1513/300/2151 |
| SLH-DSA-SHAKE-128f | pqcrypto-sphincsplus 0.7.2 | proxy: SPHINCS+ r3.1 simple | 32 | 17088 | 778.9 | 18619.0 | 21385.2 | 1046.7 | 1250.0 | 199894 | 1264/300/1884 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (1T) | standard | 32 | 17088 | 230.6 | 5715.1 | 6439.6 | 365.0 | 410.2 | 69705 | 3883/523/5464 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (FastPool 14T) | standard | 32 | 17088 | 222.8 | 852.6 | 1222.1 | 350.0 | 405.1 | 66849 | 4340/3480/5630 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 (FastPool 14T + cache d=5) | standard | 32 | 17088 | 131666.6 | 793.0 | 1657.5 | 355.3 | 405.5 | 67859 | 50/3556/5561 |
| FAEST-128s | faest 0.3.0 | standard | 32 | 4506 | 0.0 | 14030.6 | 20406.4 | 12243.5 | 12743.8 | 2338182 | 11029998/300/1000 |
| FAEST-128s | faest 0.3.0 (unpacked key) | standard | 32 | 4506 | 6.0 | 13796.9 | 20456.9 | 12174.5 | 12986.3 | 2324997 | 164814/300/1000 |
| FAEST-128f | faest 0.3.0 | standard | 32 | 5924 | 0.0 | 3951.4 | 4532.6 | 3214.3 | 3609.8 | 613844 | 11278954/754/1000 |
| FAEST-128f | faest 0.3.0 (unpacked key) | standard | 32 | 5924 | 6.0 | 4043.6 | 4816.6 | 3218.5 | 3648.2 | 614656 | 161006/730/1000 |
| FAEST-EM-128s | faest 0.3.0 | standard | 32 | 3906 | 0.0 | 8252.3 | 12624.6 | 6851.6 | 7567.0 | 1308470 | 10140170/351/1000 |
| FAEST-EM-128f | faest 0.3.0 | standard | 32 | 5060 | 0.0 | 2939.2 | 3546.1 | 2277.7 | 2618.2 | 434982 | 10657211/1007/1000 |

Verify gas = 3000 × verify p50 / secp256k1 recover p50 (15.71 µs). Multi-threaded and GPU rows report wall-clock latency using all listed threads, not per-core cost. GPU and batch rows time signing only; their verify columns use mach205's CPU single-signature verifier (1T).

## Distinct-key batch verify (mach205)

| Scheme | Implementation | Batch | Verify p50 µs/sig | Verify p99 µs/sig | Throughput k sig/s (p50) | n |
|---|---|---:|---:|---:|---:|---:|
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 CPU verify_batch (14T) | 64 | 7.106 | 13.370 | 140.7 | 4325 |
| SLH-DSA-SHA2-128s | mach205 b2c2cb1 CPU verify_batch (14T) | 256 | 4.267 | 6.461 | 234.4 | 1835 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 CPU verify_batch (14T) | 64 | 13.439 | 29.084 | 74.4 | 2138 |
| SLH-DSA-SHA2-128f | mach205 b2c2cb1 CPU verify_batch (14T) | 256 | 11.221 | 15.157 | 89.1 | 1000 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 CPU verify_batch_shake (14T) | 64 | 30.429 | 123.937 | 32.9 | 1000 |
| SLH-DSA-SHAKE-128s | mach205 b2c2cb1 CPU verify_batch_shake (14T) | 256 | 18.942 | 68.173 | 52.8 | 1000 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 CPU verify_batch_shake (14T) | 64 | 50.489 | 85.807 | 19.8 | 1000 |
| SLH-DSA-SHAKE-128f | mach205 b2c2cb1 CPU verify_batch_shake (14T) | 256 | 42.709 | 65.137 | 23.4 | 1000 |

Each call verifies `Batch` signatures under distinct keys and messages (empty context) and checks every verdict; µs/sig = call wall-clock / Batch. Setup also checks that one tampered signature is rejected.

CSV written to results/pqsig-aarch64-asm+metal-b2c2cb1.csv
Batch-verify CSV written to results/pqsig-aarch64-asm+metal-b2c2cb1-batch-verify.csv
