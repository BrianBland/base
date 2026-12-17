# Post-quantum Base prototype: measurements

Every number here was measured on this branch unless it is marked "computed". Each section names its sources;
raw outputs are under [`reports/`](reports/). Recommendations that follow from these numbers are in
[REPORT.md](REPORT.md).

## Machines and caveats

| Name | Machine | Used for |
|---|---|---|
| devbox | AMD Ryzen AI Max+ 395 (Zen 5, AVX-512, SHA-NI), 16 cores / 32 threads, Radeon 8060S (gfx1151, ROCm), 125 GiB, Linux | benchmarks, the Docker devnet, load tests, aggregation |
| Mac | Apple M4 Max, 14 cores, 36 GB, macOS | benchmarks, the recovery prover, the browser |

- The devbox also runs a live Base mainnet node. Benchmarks ran at a 1-minute load average of 2 to 21; load
  tests ran higher because the load generator shares the machine with the devnet. Treat load-test latencies as
  indicative.
- The Mac was usually loaded (load average 5 to 60, at times 200). Mac timings are rough; sizes, gas and cycle
  counts do not depend on load.
- "Gas by time" is `3,000 × t / t_ECRECOVER` with `ECRECOVER` measured in the same run.

## 1. Signature schemes

### Sizes and operation times in Base

Criterion, release build of `base-common-pq` (`crates/common/pq/benches/pq_signatures.rs`) at `a2e10ec63c` on
the devbox (load 4 to 8), FAEST rows at `50a071e371` (load 5 to 10); "verify, Mac" is the precompile bench (section 2). These are the implementations
Base runs: `fn-dsa` 0.4 (Falcon), `lean_sphincs` (leanVM `b813e679`), `slh-dsa` 0.2 (SLH-DSA), `aws-lc-rs`
(ML-DSA verify, P-521 verify), `fips204` 0.5 (ML-DSA keygen and signing), `commonware-cryptography-faest` (FAEST v3, unreleased, Commonware
monorepo `4c4c75f`).

| Scheme | Standard | Public key, bytes | Signature, bytes | Key generation | Sign | Verify, devbox | Verify, Mac | Address from key |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| secp256k1 (recover) | SEC 2 | 0 (recovered) | 65 | n/a | 15.0 µs | 22.3 µs | 17.1 µs | n/a |
| Falcon-512 | FN-DSA draft (FIPS 206 unpublished) | 897 (0 once registered) | 666 | 2.51 ms | 131 µs | 7.6 µs | 13.3 µs | 1.55 µs |
| ML-DSA-44 | FIPS 204 | 1,312 | 2,420 | 105 µs | 521 µs | 21.4 µs | 12.7 to 14.4 µs | 2.2 µs |
| ML-DSA-65 | FIPS 204 | 1,952 | 3,309 | 230 µs | 476 µs | 34.1 µs | 21.5 µs | 3.3 µs |
| ML-DSA-87 | FIPS 204 | 2,592 | 4,627 | 336 µs | 317 µs | 54.7 µs | 35.0 µs | 4.4 µs |
| SLH-DSA-SHA2-128s | FIPS 205 | 32 | 7,856 | 15.6 ms | 119 ms | 122 µs | 84 µs | 0.24 µs |
| SLH-DSA-SHA2-128f | FIPS 205 | 32 | 17,088 | 287 µs | 6.70 ms | 397 µs | 233 µs | 0.24 µs |
| SLH-DSA-SHAKE-128s | FIPS 205 | 32 | 7,856 | 74.3 ms | 544 ms | 538 µs | 315 µs | 0.24 µs |
| SLH-DSA-SHAKE-128f | FIPS 205 | 32 | 17,088 | 1.16 ms | 26.7 ms | 1.56 ms | 914 µs | 0.24 µs |
| leanSPHINCS | none (leanVM) | 32 | 7,740 | 67.3 ms | 128 ms | 129 µs | 119 µs | 0.24 µs |
| FAEST-128s | NIST additional signatures, round 2 (FAEST v3) | 32 | 4,066 | 0.46 µs | 2.04 ms | 1.24 ms | 1.97 ms | 0.24 µs |
| FAEST-128f | NIST additional signatures, round 2 (FAEST v3) | 32 | 5,170 | 0.46 µs | 383 µs | 214 µs | 299 µs | 0.24 µs |
| P-521 (classical) | FIPS 186-5 | 67 (compressed) | 132 | 399 µs | 890 µs | 244 µs | 218 µs | 0.24 µs |

- **Signing with `mach205`.** The SLH-DSA rows sign with `slh-dsa`. With the opt-in `mach205` feature (the
  owner's experimental FIPS 205 signer, `b2c2cb1`, unaudited, not hardened against timing side channels) Base
  signs the same bytes much faster; see the implementation matrix below and section 5.
- **ML-DSA signing uses `fips204`**, which is about ten times slower than `aws-lc-rs` (48 µs) because Base signs
  deterministically from a seed in `no_std` builds. Verification uses `aws-lc-rs`, cross-checked against
  `fips204` and NIST ACVP vectors.
- **SLH-DSA verification time depends on the signature** (section 2); these are one fixed signature each.
- **FAEST verification is the slowest of the NIST options**: 4 to 58 times ML-DSA, and FAEST-128s still caps
  builder throughput (section 6). Commonware's FAEST v3 verifies about 6 times faster than `faest` 0.3 (v2,
  7.81 ms and 1.29 ms on the devbox) with 10 to 13% smaller signatures.
- P-521 verifies with `aws-lc-rs` in native builds and RustCrypto `p521` 0.13 (828 µs devbox, 676 µs Mac) in
  browser and `no_std` builds.

### Implementation matrix

Every Rust implementation of each scheme in the `pqsig-matrix` harness (raw rows and per-run markdown:
[`reports/pqsig-matrix/`](reports/pqsig-matrix/)). Single-threaded unless noted. "default" is how Base release
binaries are built (no `target-cpu`); "native" adds `-C target-cpu=native`. Devbox `THREADS=28` for `mach205`
and FAEST rows (load 4 to 20), `THREADS=16` for the rest (load 1.8 to 4.1); Mac with `sha2`/`sha3` `asm`
features (load 5 to 60). Before timing, every implementation of a standard verified every other's signatures;
PQClean/liboqs SPHINCS+ r3.1 and Falcon round 3 are not wire-compatible with FIPS 205 / `fn-dsa` and appear only
in the raw rows. Gas by time is the devbox default build; `fips205` rows are from the earlier run (`ECRECOVER` 21.8 µs), the rest from the `b2c2cb1` run (22.5 µs).

| Scheme | Implementation | Sign, devbox default / native | Verify, devbox default / native | Sign / verify, Mac | Gas by time |
|---|---|---|---|---|---:|
| SLH-DSA-SHA2-128s | `fips205` 0.5.0 | 198 / 192 ms | 186 / 193 µs | 122 ms / 121 µs | 25,564 |
| SLH-DSA-SHA2-128s | `slh-dsa` 0.2.0 (Base) | 113 / 130 ms | 110 / 123 µs | 92 ms / 79 µs | 14,620 |
| SLH-DSA-SHA2-128s | `mach205` `b2c2cb1`, 1 thread | **13.9** / 13.9 ms | **23.5** / 23.4 µs | 34.6 ms / 37.7 µs | 3,133 |
| SLH-DSA-SHA2-128s | `mach205`, 28 threads (Mac 14) / + top tree / + depth-2 cache | 1.07 / 0.94 / **0.86** ms | 23.4 µs | 6.36 / 4.17 / 2.95 ms | — |
| SLH-DSA-SHA2-128s | `mach205`, GPU (ROCm + 24 threads / Metal + 10) / + depth-2 cache / batch 16 per signature | 0.59 / 0.51 / **0.50** ms | — | 1.04 / 0.91 / 0.86 ms | — |
| SLH-DSA-SHA2-128f | `fips205` / `slh-dsa` / `mach205` 1 thread | 9.41 / 5.46 / 0.78 ms | 546 / 345 / 67.7 µs | 5.80 / 3.99 / 1.72 ms; 358 / 254 / 113 µs | 75,233 / 46,053 / 9,027 |
| SLH-DSA-SHA2-128f | `mach205`, 28 threads + depth-5 cache / GPU batch 16 per signature | 74 / 42 µs | 67.9 / 65.1 µs | 578 µs / — | — |
| SLH-DSA-SHAKE-128s | `fips205` / `slh-dsa` / `mach205` 1 thread | 990 / 564 / 51.4 ms | 1,008 / 536 / 69.4 µs | 653 / 320 / 119 ms; 665 / 304 / 131 µs | 138,884 / 71,480 / 9,253 |
| SLH-DSA-SHAKE-128s | `mach205`, 28 threads + depth-2 cache / GPU + depth-2 cache | 2.67 / 1.56 ms | 68.3 µs | 11.5 / 2.15 ms | — |
| SLH-DSA-SHAKE-128f | `fips205` / `slh-dsa` / `mach205` 1 thread | 47.0 / 27.2 / 2.52 ms | 2,738 / 1,627 / 185 µs | 31.0 / 15.8 / 5.72 ms; 1,786 / 910 / 365 µs | 377,155 / 216,947 / 24,613 |
| SLH-DSA-SHAKE-128f | `mach205`, 28 threads + depth-5 cache / GPU batch 16 per signature | 198 / 130 µs | 182 µs | 793 µs / — | — |
| ML-DSA-44 | `aws-lc-rs` 1.19.0 (Base verify) | 48.5 / 48.4 µs | 17.3 / 16.9 µs | 34.9 / 12.3 µs | 2,386 |
| ML-DSA-44 | `libcrux-ml-dsa` 0.0.13 (`simd256` / `simd128`) | 48.9 / **30.8** µs | 23.7 / **13.6** µs | 65.2 / 22.0 µs | 3,258 |
| ML-DSA-44 | `pqcrypto-mldsa` 0.1.2 (PQClean AVX2 / NEON) | **31.6** / 31.8 µs | **14.9** / 15.2 µs | 42.3 / 16.1 µs | 2,057 |
| ML-DSA-44 | `fips204` 0.5.0 (Base signing) / `ml-dsa` 0.1.3 | 245 / 224 µs (native 103 / 126) | 72.5 / 65.8 µs (native 51.7 / 62.3) | 117 / 117 µs; 45.4 / 37.7 µs | 9,991 / 9,057 |
| ML-DSA-65 | `aws-lc-rs` / `libcrux` / `pqcrypto` | 74.9 / 84.8 / 54.4 µs (native libcrux 55.1) | 27.7 / 40.1 / 24.3 µs (native libcrux 20.5) | 54.5 / 113 / 71.0 µs; 20.4 / 36.3 / 26.7 µs | 3,813 / 5,524 / 3,342 |
| ML-DSA-87 | `aws-lc-rs` / `libcrux` / `pqcrypto` | 96.6 / 110 / 66.6 µs (native libcrux 72.4) | 44.1 / 65.1 / 37.8 µs (native libcrux 31.4) | 73.7 / 143 / 88.8 µs; 34.2 / 59.0 / 43.5 µs | 6,077 / 8,961 / 5,212 |
| FAEST-128s | `commonware-cryptography-faest` v3 (Base, Base's criterion bench) | 2.04 ms | 1.24 ms | 2.6 ms / 1.97 ms | 164,600 |
| FAEST-128s / -EM-128s (v2) | `faest` 0.3.0 | 7.58 / 8.49 ms; EM 6.46 / 6.17 ms | 6.05 / 5.57 ms; EM 4.87 / 4.25 ms | 14.0 / 12.2 ms; EM 8.25 / 6.85 ms | 816,160 |
| FAEST-128f | `commonware-cryptography-faest` v3 (Base, Base's criterion bench) | 383 µs | 214 µs | 0.44 ms / 299 µs | 28,500 |
| FAEST-128f / -EM-128f (v2) | `faest` 0.3.0 | 1.21 / 1.25 ms; EM 0.97 / 1.01 ms | 1.05 / 1.06 ms; EM 0.85 / 0.81 ms | 3.95 / 3.21 ms; EM 2.94 / 2.28 ms | 141,128 |
| Falcon-512 | `fn-dsa` 0.4.0 (Base; runtime AVX2) | 127 / 119 µs | 10.1 / 9.6 µs | 110 µs / 14.0 µs | 1,391 |
| leanSPHINCS | `lean_sphincs` leanVM `b813e67` (Base) | 128 / **101** ms | 125 / **103** µs | 88 ms / 86.5 µs | 17,273 |

Distinct-key batch verification with `mach205` (`verify_batch`, devbox 28 threads / Mac 14 threads, batch of
256): 1.9 / 4.3 µs per SLH-DSA-SHA2-128s signature, 5.7 / 11.2 µs SHA2-128f, 4.1 / 18.9 µs SHAKE-128s. The ROCm
batch verifier matched the CPU one; the GPU adds nothing to verification.

- **`mach205` is the fastest SLH-DSA implementation measured, by a wide margin.** Single-threaded on the
  devbox it signs SHA2-128s 8.1 times faster than `slh-dsa` and verifies 4.7 times faster (23.5 µs, level with
  `ECRECOVER`); with threads and a cached hypertree it signs in 0.86 ms, and with the ROCm GPU in 0.50 ms.
  Every `mach205` mode produced byte-identical FIPS 205 signatures. Its earlier releases measured 77 ms
  (`5afbfa0`) and 22.0 ms (`ada2cd4`) single-threaded on the devbox.
- **`slh-dsa` 0.2 is the fastest audited-lineage FIPS 205 crate**: about 1.7 to 1.8 times faster than `fips205`,
  byte-identical output. Base verifies with it.
- **`-C target-cpu=native` is not a free win on Zen 5.** It speeds compile-time-SIMD code (`fips204` 2.4×,
  `libcrux-ml-dsa` 1.6×, leanSPHINCS 1.27×) but slows hash-bound `slh-dsa` (SHA2 8 to 15%, SHAKE 60%).
  Runtime-dispatching crates (`aws-lc-rs`, `pqcrypto-*`, `fn-dsa`, `mach205`, `sha2`) are unaffected.
- **`fips205` needs `sha2/asm` on aarch64**; without it SHA-256 is software (4.3× slower).
- **ML-DSA:** `pqcrypto-mldsa` and `aws-lc-rs` are fastest in a default build; `aws-lc-rs` is backed by a
  FIPS 140-3 validated module. **Falcon-512:** `fn-dsa` 0.4 is the only crate in Base's (pre-FIPS 206) format.
- **FAEST:** Base uses Commonware's FAEST v3 crate (unreleased, monorepo `4c4c75f`, tested against the FAEST
  team's v3 known answers); it replaced AIT's `faest` 0.3 (FAEST v2). The v2 EM (Even-Mansour) variants were 15
  to 25% faster than v2 AES; Base implements the AES variants only.
- **Commonware's other PQ crates** (same monorepo rev, Mac at load 18 to 26): ML-DSA-44 native 29 µs sign /
  13 µs verify, FN-DSA-512 430 µs / 6.4 µs (integer-only signing), SLH-DSA-SHA2-128s 37.6 ms / 43 µs. Their API
  signs and verifies only `union_unique(namespace, message)`, so Base uses them to verify P2P identities
  (section 5) but not for transactions or the verify precompiles, which take standard FIPS signatures.

In a browser (WebAssembly build of the same crates, headless Chrome on the Mac, one sample each):

| Operation | secp256k1 | Falcon-512 | leanSPHINCS |
|---|---|---|---|
| Key generation | 3.6 ms | 6.6 ms | 61 ms |
| Sign | 1.5 ms | 3.2 ms | 127 ms |
| Verify | 1.1 ms | 0.2 ms | 0.4 ms |

The playground's M-of-N tab signed a P-521 owner's share in 3.6 ms, Falcon-512 + P-521 in 6.4 ms and
Falcon-512 + SLH-DSA-SHA2-128s in 697 ms ([devnet run](reports/devnet-e2e-all-schemes.md#playground-in-a-browser)).

<a id="2-verify-precompiles-and-suggested-gas"></a>

## 2. Gas

### Verify precompiles

Criterion on the precompile entry point with valid inputs (`crates/common/precompiles/benches/pq_verify.rs`):
devbox at `a2e10ec63c` (FAEST at `50a071e371`), two runs at load 4 to 21 (`ECRECOVER` 22.4 to 22.7 µs); Mac at
the commits that added each scheme (`ECRECOVER` 16.0 to 16.3 µs). Prices follow the slower machine and never go below `ECRECOVER`.

| Precompile | Address | Devbox | Mac | Gas by time, devbox | Gas by time, Mac | Worst-case factor | Adopted gas |
|---|---|---:|---:|---:|---:|---:|---:|
| `ECRECOVER` | `0x…0001` | 22.4 to 22.7 µs | 16.3 to 19.5 µs | 3,000 | 3,000 | — | 3,000 (existing) |
| `P256VERIFY` | `0x…0100` | 131.7 to 131.8 µs | 172.6 µs | 17,500 | 31,800 | — | 6,900 (existing) |
| Falcon-512 | `0x…0201` | 7.63 to 7.66 µs | 20.9 µs | 1,015 | 3,220 | — | **3,000** |
| leanSPHINCS | `0x…0202` | 128.7 to 129.1 µs | 87.7 to 100.4 µs | 17,100 | 15,450 to 16,100 | not checked | **17,000** |
| SLH-DSA-SHA2-128s | `0x…0203` | 121.7 to 123.0 µs | 84 µs | 16,200 | 15,460 | 1.78 (+2%) | **30,000** |
| P-521 | `0x…0205` | 246.9 to 248.1 µs | 216 to 217 µs | 32,800 | 39,500 to 39,900 | — | **40,000** |
| ML-DSA-44 | `0x…0206` | 21.4 to 21.6 µs | 12.7 to 14.4 µs | 2,850 | 2,650 | — | **3,000** |
| ML-DSA-65 | `0x…0207` | 34.3 to 34.7 µs | 21.5 µs | 4,580 | 3,960 | — | **5,000** |
| ML-DSA-87 | `0x…0208` | 54.5 to 55.1 µs | 35.0 µs | 7,270 | 6,440 | — | **8,000** |
| SLH-DSA-SHA2-128f | `0x…0209` | 400.2 to 401.1 µs | 233 µs | 53,200 | 42,800 | 1.84 (+2%) | **100,000** |
| SLH-DSA-SHAKE-128s | `0x…020a` | 538.8 to 543.6 µs | 315 µs | 71,800 | 58,000 | 1.78 (+2%) | **131,000** |
| SLH-DSA-SHAKE-128f | `0x…020b` | 1.552 to 1.569 ms | 914 µs | 207,000 | 168,200 | 1.84 (+2%) | **390,000** |
| FAEST-128s | `0x…020c` | 1.242 to 1.246 ms | 1.97 ms | 164,600 | 369,400 | — | **370,000** |
| FAEST-128f | `0x…020d` | 214.9 to 215.8 µs | 299 µs | 28,500 | 56,100 | — | **57,000** |

- **SLH-DSA worst case.** Verification walks WOTS+ hash chains whose length depends on the data: for the 128s
  sets about 2,143 hashes on average and 3,823 at most (factor 1.78), for the 128f sets about 6,260 and 11,540
  (1.84). The factor is computed, not measured; an invalid signature can be ground part of the way there and the
  precompile does the work before failing. 2% more covers where the one benchmarked signature sits.
- **SLH-DSA-SHA2-128s dropped from 175,000 to 30,000** when Base moved from `fips205` (524 µs on the Mac) to
  `slh-dsa` (84 µs). With `mach205` as the verifier it would be about 6,000.
- **Falcon-512** stays at `ECRECOVER` parity (about 1,000 is justified on the devbox alone); by the `P256VERIFY`
  precedent leanSPHINCS would be about 6,800.
- **FAEST is priced from the Mac**; the devbox alone would justify 164,600 and 28,500. Moving from `faest` 0.3
  (FAEST v2) to Commonware's v3 cut the prices from 2,273,000 and 599,000.
- `eth_estimateGas` of a bare call to each precompile is dominated by calldata: 84,274 (Falcon-512, 1,595 bytes),
  171,972 / 233,648 / 312,801 (ML-DSA-44/65/87), 339,652 (SLH-DSA-SHA2-128s), 334,915 (leanSPHINCS), 710,684
  (SLH-DSA 128f sets, 17,152 bytes), 461,028 / 228,366 (FAEST-128s/f), 65,090 (P-521).

### Transaction authentication

Authentication ([SPEC section 3](SPEC.md#intrinsic-gas)) charges the scheme's verification gas, 2,100 for the
account read, and 16 gas per byte of the auth blob (20-byte authenticator, key, signature). The per-byte charge
dominates every scheme except FAEST-128s and the SLH-DSA SHAKE sets.

| Authentication | Auth blob bytes | Verification | Reads | Per-byte charge | Total | Against secp256k1 |
|---|---:|---:|---|---:|---:|---:|
| secp256k1 | 65 (not metered) | 3,000 | 2,100 | 0 | 5,100 | 1× |
| Falcon-512, registered key | 686 | 3,000 | 2,100 + 2,700 key load | 10,976 | 18,776 | 3.7× |
| Falcon-512, full form | 1,583 | 3,000 | 2,100 | 25,328 | 30,428 | 6.0× |
| P-521 (classical) | 219 | 40,000 | 2,100 | 3,504 | 45,604 | 8.9× |
| ML-DSA-44 | 3,752 | 3,000 | 2,100 | 60,032 | 65,132 | 12.8× |
| ML-DSA-65 | 5,281 | 5,000 | 2,100 | 84,496 | 91,596 | 18.0× |
| ML-DSA-87 | 7,239 | 8,000 | 2,100 | 115,824 | 125,924 | 24.7× |
| FAEST-128f | 5,222 | 57,000 | 2,100 | 83,552 | 142,652 | 28× |
| leanSPHINCS | 7,792 | 17,000 | 2,100 | 124,672 | 143,772 | 28× |
| SLH-DSA-SHA2-128s | 7,908 | 30,000 | 2,100 | 126,528 | 158,628 | 31× |
| SLH-DSA-SHAKE-128s | 7,908 | 131,000 | 2,100 | 126,528 | 259,628 | 51× |
| SLH-DSA-SHA2-128f | 17,140 | 100,000 | 2,100 | 274,240 | 376,340 | 74× |
| FAEST-128s | 4,118 | 370,000 | 2,100 | 65,888 | 437,988 | 86× |
| SLH-DSA-SHAKE-128f | 17,140 | 390,000 | 2,100 | 274,240 | 666,340 | 131× |
| 2-of-2, secp256k1 + Falcon-512 | 1,763 | 6,000 | 4,200 | 28,208 | 38,408 | 7.5× |
| 2-of-2, secp256k1 + leanSPHINCS | 7,972 | 20,000 | 4,200 | 127,552 | 151,752 | 30× |

Configurable accounts pay one more cold storage read (2,100), of the stored configuration hash, and 20,000
more at configuration version 0.

### Stateful and proof operations

| Operation | Measured | Adopted gas |
|---|---|---|
| Register a Falcon-512 key (`0x…aa05`), new entry | one new account and an 899-byte code deposit | 204,800 (2,600 if already registered) |
| Configurable account: first-use write of the configuration hash | one new storage slot | 20,000 |
| Configurable account: read of the configuration hash | one cold storage read | 2,100 |
| Seed-ownership recovery proof verification | 13.2 ms (Mac, load about 150) | 1,800,000 (provisional), plus 16 per byte of a 223 KB proof: about 5.4 million in total |
| Aggregate proof verification, if it were charged onchain | 7.4 to 9.0 ms for 1 to 4,096 signatures | not charged; by time about 1.0 to 1.2 million per proof, about 1,200 per signature at 1,000 per proof |

## 3. Transactions on the devnet

Receipts from `base-pq e2e` on the Docker devnet at `50a071e371` (release build, 200 ms blocks, SLH-DSA-SHA2-128s
sequencer signing directly with `mach205`, required `/base/pq-transport/2` with direct SLH-DSA identities, PQ
system addresses): **117 of 117 steps passed** ([report](reports/devnet-e2e-commonware.md); the same run at
`1cfb257e36` with `/base/pq-transport/1` and FAEST v2: [report](reports/devnet-e2e-nist-schemes.md)). Rows marked † are
from the earlier [Phase 4 run](reports/devnet-e2e-phase4.md) and [Falcon-512 sequencer run](reports/devnet-e2e-falcon-sequencer.md).
Base bills the declared gas limit, so gas used reflects the runner's tight gas limit.

| Transaction | Sender alone: gas / bytes | secp256k1 sender, PQ payer: gas / bytes | Auth bytes |
|---|---|---|---:|
| EIP-1559 transfer | 25,200 / 112 | — | 65 |
| Base transaction, bare secp256k1 | 26,820 / 122 | — | 65 |
| Falcon-512, registered key | 40,496 / 765 | 48,196 / 831 | 686 |
| Falcon-512, full form | 52,148 / 1,662 | 59,848 / 1,728 | 1,583 |
| P-521 (classical) | 67,324 / 298 | 75,024 / 363 | 219 |
| ML-DSA-44 | 86,852 / 3,832 | 94,552 / 3,897 | 3,752 |
| ML-DSA-65 | 113,316 / 5,361 | 121,016 / 5,426 | 5,281 |
| ML-DSA-87 | 147,644 / 7,319 | 155,344 / 7,384 | 7,239 |
| FAEST-128f | 164,372 / 5,302 | 172,072 / 5,367 | 5,222 |
| leanSPHINCS | 165,492 / 7,872 | 173,192 / 7,937 | 7,792 |
| SLH-DSA-SHA2-128s | 180,348 / 7,988 | 188,048 / 8,053 | 7,908 |
| SLH-DSA-SHAKE-128s | 281,348 / 7,988 | 289,048 / 8,053 | 7,908 |
| SLH-DSA-SHA2-128f | 398,060 / 17,220 | 405,760 / 17,285 | 17,140 |
| FAEST-128s | 459,708 / 4,198 | 467,408 / 4,263 | 4,118 |
| SLH-DSA-SHAKE-128f | 688,060 / 17,220 | 695,760 / 17,285 | 17,140 |

| Account operation | Gas used | Transaction bytes | Auth bytes |
|---|---:|---:|---:|
| Falcon-512 key registration | 265,148 | 2,699 | 1,583 |
| Native 2-of-2 transfer, secp256k1 + Falcon-512 (first / subsequent) | 80,128 / 60,128 | 1,843 | 1,763 |
| Native 2-of-2 `updateConfig`, secp256k1 + Falcon-512 | 126,564 | 2,239 | 1,763 |
| Native 2-of-2 transfer, secp256k1 + leanSPHINCS (first / subsequent) | 193,472 / 173,472 | 8,052 | 7,972 |
| Native 2-of-2 `updateConfig`, secp256k1 + leanSPHINCS | 239,908 | 8,448 | 7,972 |
| 2-of-3 (Falcon-512, SLH-DSA-SHA2-128s, P-521), Falcon-512 + P-521 | 119,976 | 2,021 | 1,941 |
| 2-of-3, Falcon-512 + SLH-DSA-SHA2-128s | 233,016 | 9,711 | 9,631 |
| 2-of-3, SLH-DSA-SHA2-128s + P-521 | 248,176 | 8,346 | 8,266 |
| Weighted 2-1-1 account, heavy owner alone | 52,104 | 277 | 199 |
| Solidity 2-of-2 deployment | 946,088 | 4,249 | n/a |
| Solidity 2-of-2 `execute`, Falcon-512 / leanSPHINCS | 116,271 / 410,122 | 2,136 / 8,312 | n/a |
| `ActivationRegistry.activate(Secp256k1Tripwire)`, leanSPHINCS admin † | 259,228 | 7,911 | 7,792 |
| leanSPHINCS system owner calling `SequencerFeeVault.setRecipient` † | 348,084 | 7,911 | 7,792 |

The pool rejected, as it should: a corrupted signature of every scheme; a signature-only Falcon-512 transfer
before registration; a 2-of-3 with one signature ("signer weights do not reach the threshold"); a 2-of-3 with
all three and a weighted account's heavy plus light owner ("superfluous signature"); and the old configuration
after `updateConfig`. The native 2-of-2 costs about half the gas of the contract for Falcon-512 and about 40%
for leanSPHINCS.

## 4. L1 data

Production batcher path in the in-memory harness (`base-action-harness`, `da::measure_pq_da`): single batches,
Brotli quality 9, 100 distinct transfers per batch. Source: [reports/da-measurements.md](reports/da-measurements.md).
SLH-DSA-SHA2-128s is the same size as SHAKE-128s and is shown from that row. Aggregated rows are computed from
these figures and the proof sizes in section 7, with one 290 KB proof per batch.

| Sender transaction | Raw bytes | Bytes posted to L1 | Against EIP-1559 | Per 130,020-byte blob | Transactions per second at 6 / 14 / 21 blobs per 12 s |
|---|---:|---:|---:|---:|---|
| EIP-1559 transfer | 112 | 88.6 | 1× | 1,467 | 734 / 1,712 / 2,568 |
| Base transaction, bare secp256k1 | 123 | 87.7 | 1× | 1,482 | 741 / 1,729 / 2,594 |
| Base transaction, named secp256k1 | 163 | 109.1 | 1.2× | 1,192 | 596 / 1,391 / 2,086 |
| Falcon-512, registered key | 766 | 704 | 7.9× | 185 | 92 / 215 / 323 |
| Falcon-512, full form | 1,663 | 1,600.3 | 18× | 81 | 41 / 95 / 142 |
| ML-DSA-44 | 3,832 | 3,767.8 | 43× | 34.5 | 17 / 40 / 60 |
| FAEST-128s | 4,198 | 4,122.2 | 47× | 31.5 | 16 / 37 / 55 |
| FAEST-128f | 5,302 | 5,183.5 | 58× | 25.1 | 13 / 29 / 44 |
| ML-DSA-65 | 5,361 | 5,299.0 | 60× | 24.5 | 12 / 29 / 43 |
| ML-DSA-87 | 7,319 | 7,255.8 | 82× | 17.9 | 9 / 21 / 31 |
| leanSPHINCS | 7,872 | 7,875.9 | 89× | 16.5 | 8 / 19 / 29 |
| SLH-DSA-SHA2-128s / SHAKE-128s | 7,988 | 7,991.9 | 90× | 16.3 | 8 / 19 / 28 |
| SLH-DSA-SHA2-128f / SHAKE-128f | 17,220 | 17,223.9 | 194× | 7.5 | 4 / 9 / 13 |
| leanSPHINCS, one proof per 100 signatures (computed) | n/a | 3,029 | 34× | 42.9 | 21 / 50 / 75 |
| leanSPHINCS, one proof per 1,000 signatures (computed) | n/a | 419 | 4.7× | 310 | 155 / 362 / 543 |
| leanSPHINCS, one proof per 10,000 signatures (computed) | n/a | 158 | 1.8× | 823 | 411 / 960 / 1,440 |

PQ keys and signatures do not compress at all. A secp256k1 sender with a PQ payer posts about 65 bytes more than
the PQ sender row (Falcon-512: 1,665.4).

## 5. Unsafe block signing and consensus P2P

Each sequencer key option on the devnet at `1cfb257e36`, with the consensus P2P identity on the same scheme
(direct unless the row says epoch) and `/base/pq-transport/1` required; rows marked ‡ are the rerun at `50a071e371`
with `/base/pq-transport/2` (Commonware ML-KEM-768 and identity verification, FAEST v3;
[log](reports/devnet-cw-campaign.txt)). "Ahead of timestamp" is when the follower
enqueued each block relative to the block's own timestamp (negative means before it; blocks are sealed about
185 ms ahead), over 225 idle blocks and 199 to 200 blocks at 1,000 named secp256k1 TPS
([scripts](reports/scripts/), [log](reports/devnet-nist-campaign.txt)). Sign is the sequencer's own startup
measurement on the devbox for `mach205` rows and the criterion bench otherwise; extra bytes are per gossiped
block against today's 65-byte secp256k1 signature, before snappy.

| Sequencer key | Extra bytes per block | Sign | Verify | Follower, idle: p50 / p99 | Follower, 1,000 TPS: p50 / p99 / max |
|---|---:|---:|---:|---|---|
| secp256k1 (today) | 0 | 15 µs | 22 µs | n/a | n/a |
| Falcon-512 ‡ | 1,499 | 131 µs | 7.6 µs | −195 / −194 ms | −184 / −128 / +51 ms |
| ML-DSA-44 ‡ | 3,668 | 521 µs | 21.4 µs | −194 / −193 ms | −183 / −174 / −71 ms |
| ML-DSA-65 | 5,197 | 476 µs | 34.1 µs | not run | not run |
| ML-DSA-87 | 7,155 | 317 µs | 54.7 µs | −194 / −193 ms | −183 / −141 / +41 ms |
| SLH-DSA-SHA2-128s, `mach205` 8 threads | 7,824 | 1.56 to 1.94 ms (1.78 to 1.83 ms ‡) | 122 µs | −192 / −189 ms (−193 / −191 ms ‡) | −182 / −170 / −109 ms |
| SLH-DSA-SHA2-128s, `mach205` 1 thread | 7,824 | 11.3 to 12.8 ms | 122 µs | −184 / −179 ms | −173 / −135 / −57 ms |
| SLH-DSA-SHA2-128f, `mach205` 8 threads | 17,056 | 0.13 to 0.20 ms | 397 µs | −195 / −193 ms | −183 / −177 / −74 ms |
| SLH-DSA-SHAKE-128s, `mach205` 8 threads | 7,824 | 5.1 to 5.4 ms | 538 µs | −188 / −185 ms | −178 / −171 / −4 ms |
| SLH-DSA-SHAKE-128f, `mach205` 8 threads | 17,056 | 0.35 to 0.36 ms | 1.56 ms | −193 / −190 ms | −182 / −176 / +7 ms |
| leanSPHINCS, direct (earlier run) | 7,708 | 124 to 128 ms | 129 µs | −65 / −44 ms | −53 / −24 ms (+1,107 / +7,030 ms with the load generator signing leanSPHINCS on the same CPUs) |
| `EpochXmss`, leanSPHINCS root | 10,288 | 47.8 µs | 57 µs cached / 174 µs uncached | −196 / −194 ms | −184 / −136 / +42 ms |
| `EpochXmss`, FAEST-128f root ‡ | 7,718 | 47.2 µs | 53 µs cached / 259 µs uncached | −195 / −194 ms | −184 / −177 / −24 ms |
| `EpochXmss`, other roots (bench only) | 6,248 (ML-DSA-44) to 19,636 (SLH-DSA 128f) | 47 to 56 µs | 51 to 81 µs cached | not run | not run |

- **Any stateless NIST key now signs blocks fast enough.** With `mach205`, direct SLH-DSA signing takes 0.13 to
  5.4 ms on 8 threads, and even one thread (SHA2-128s, about 12 ms) delivered blocks within 11 ms of Falcon-512.
  Direct leanSPHINCS, at 124 ms per block, was the only option that delayed blocks.
- **Setup is off the critical path:** the persistent thread pool and cached top hypertree layers took 21 ms
  (SHA2-128f) to 572 ms (SHAKE-128s) at startup.
- **Every handshake also signs.** A direct SLH-DSA identity signs each P2P handshake with the same signer; slow
  schemes (leanSPHINCS, FAEST, SLH-DSA without `mach205`) should use epoch identities (SPEC section 7.2).
- `EpochXmss` 1,024-leaf tree build: 90.1 ms devbox, 251 ms Mac. `ML-KEM-768` keygen / encapsulate / decapsulate with
  `aws-lc-rs`: 11.6 / 11.3 / 12.9 µs devbox, 10.5 / 10.4 / 9.0 µs Mac (1,184-byte key, 1,088-byte ciphertext);
  Commonware's ML-KEM-768, which `/base/pq-transport/2` uses, wraps the same `aws-lc` code (6.8 µs encapsulate
  on the Mac) and interoperates with it in both directions.
- The idle and loaded follower margins are within a few ms across every key; the loaded max reflects
  occasional scheduling hiccups on a machine at load 5 to 260, not the key.

## 6. Load on the devnet

Docker devnet on the devbox, release build, 200 ms blocks, 30-second runs, L2 gas limit 400,000,000, batcher
data throttle disabled, load generator on the same machine. Every run's detail (latency, block build,
shortfalls, funding) is in [reports/devnet-load-runs.md](reports/devnet-load-runs.md).

| Workload | Highest rate kept up with | Plateau when offered more | Transactions per block at the plateau | Block build at the plateau, p50 | Limit |
|---|---|---|---:|---:|---|
| named secp256k1 | 3,000 TPS (highest offered) | not reached | 10,000 (computed) | 28 ms at 3,000 TPS | not reached |
| Falcon-512, registered key | 7,947 at 8,000 | 8,176 | 1,644 | 45 ms | data-availability footprint |
| Falcon-512, full form | 1,998 at 2,000 | 3,615 | 723 | 20 ms | data-availability footprint |
| ML-DSA-44 | 999 at 1,000 | 1,539 to 1,545 | 308 | 17 ms | data-availability footprint |
| FAEST-128f (v3) | 1,000 at 1,000 | 1,116 | 223 | 65 ms | data-availability footprint |
| ML-DSA-65 | 999 at 1,000 | 1,095 | 219 | 18 ms | data-availability footprint |
| ML-DSA-87 | 700 at 700 | 794 | 159 | 17 ms | data-availability footprint |
| SLH-DSA-SHA2-128s (`mach205` signing) | 690 at 700 | 699 (762 to 769 with the footprint scalar at 100) | about 147 | n/a | footprint at scalar 400; the load generator's signing at scalar 100 |
| FAEST-128s (v3) | 397 at 400 | 437 to 442 | 84 to 88 | 152 ms | verification in the builder |
| SLH-DSA-SHAKE-128s (`mach205` signing) | 265 at 300 | 249 to 265 | n/a | n/a | the load generator's signing, 51 ms per transaction |
| SLH-DSA-SHA2-128f | 200 at 200 | 334 to 336 | 67 | 31 ms | data-availability footprint |
| SLH-DSA-SHAKE-128f | 300 at 300 | 335 | 67 | 126 ms | data-availability footprint, with verification close behind |
| leanSPHINCS | 99 at 100 | not measured | 148 (computed) | n/a | the load generator's signing, 127 ms per transaction |
| native 2-of-2, secp256k1 + Falcon-512 | 499 (only rate run) | not measured | not measured | n/a | not measured |

- **The data-availability footprint is the ceiling for most schemes.** Each block's footprint (the estimated
  compressed size of its transactions times a scalar, 400 by default) may not exceed the block gas limit. It
  admits about 1.15 to 1.2 MB of transactions per block whatever the scheme: 1,644 registered-key Falcon-512
  transfers, 723 full-form, 308 ML-DSA-44, 159 ML-DSA-87, 67 SLH-DSA-128f. Building such a block took 17 to
  47 ms of the 200 ms slot.
- **Verification caps FAEST-128s.** The builder executes a block's transactions one after another and stopped
  at about 150 ms of execution per 200 ms block: 84 to 88 FAEST-128s transfers (1.24 ms each to verify, about
  1.7 ms each in the builder). FAEST-128f (214 µs) reaches the footprint first, at 61 ms of execution; with FAEST
  v2 the caps were 17 and 95 transfers. SLH-DSA-SHAKE-128f (1.56 ms each) reached 123 ms of execution at its footprint
  limit. Checking signatures in parallel or in batches before execution would lift this ceiling.
- **The load generator, not the chain, limited the slow signers**: leanSPHINCS (99 TPS, 127 ms per signature)
  and SLH-DSA-SHAKE-128s (265 TPS, `mach205` single-threaded per transaction). SHA2-128s with `mach205`
  reached 769 TPS.
- Past each ceiling the excess queued and was included later; nothing was dropped. Block-to-block time stayed
  at 200 ms at the median in every run. L1 fell far behind in every run (for example 693 of 3,725 blocks safe)
  because this devnet posts one blob per L1 block.
- At equal rates, blocks of Falcon-512 transfers built faster than blocks of secp256k1 transfers (8.5 ms
  against 11.5 ms at 1,000 TPS).

### Default batcher data throttle

| Workload | Offered | Result | Latency p50 / p99 |
|---|---|---|---|
| named secp256k1 | 1,000 TPS | 100% confirmed | 129 / 202 ms |
| Falcon-512 | 1,000 TPS | 132 TPS, 70% confirmed | 4.8 s / 30 s |
| named secp256k1, immediately afterwards | 3,000 TPS | 113 TPS | 35 s / 82 s |
| leanSPHINCS, 2-of-2, Falcon-512 again | n/a | did not start: the calibration transaction was never included | n/a |

The batcher (`op-batcher`) limits the builder's block and transaction data size once the data it has not
yet posted exceeds 3.2 MB, reaching its tightest limits at 12.8 MB. Falcon-512 at 1,000 TPS produces 1.6 MB
of incompressible data per second; within seconds the batcher's log showed the per-transaction limit
falling from 19,999 bytes to about 1,110 and the per-block limit from 129,997 bytes to about 8,200. No PQ
transaction fits under 1,110 bytes, so PQ transactions stopped while 112-byte secp256k1 transactions
still flowed.

## 7. Signature aggregation (`leanSPHINCS`, `leanXMSS`, and $k$-ary recursion)

leanVM at `b813e679`, experimental prover, on the devbox. Sources:
[reports/leanvm-aggregation-devbox.md](reports/leanvm-aggregation-devbox.md) (scaling),
[reports/leanvm-aggregation.md](reports/leanvm-aggregation.md) (Mac, API notes).

| Signatures in one proof | Prove, 32 threads | Peak memory | Proof bytes | Verify |
|---|---|---|---|---|
| 1 | 37 ms | 0.3 GB | 236,304 | 7.4 ms |
| 64 | 121 ms | 1.0 GB | 278,336 | 7.9 ms |
| 128 | 200 ms | 1.7 GB | 289,888 | 8.2 ms |
| 512 | 669 ms | 6.1 GB | 312,496 | 8.2 ms |
| 2,048 | 2.57 s | 22.9 GB | 346,624 | 8.7 ms |
| 4,096 | 4.92 s | 46.4 GB | 361,520 | 9.0 ms |

- Time: fitted exponent 0.93 on 32 threads and 0.84 on 16, from 128 to 4,096 signatures.
- Memory: about 11.2 MB per signature, in steps (35 GB at 4,000, 46 GB at 4,096).
- Proof size: about 14.6 KiB per doubling. The verifier also needs 17 + 64 bytes of public claims per
  signature.
- Throughput on this machine: 584 to 973 signatures per second however 32 threads were split over 1 to 16
  processes; best was four 8-thread processes (973). One thread alone proves 86 to 111 per second.
- Break-even on bytes: one proof replaces about 38 signatures.
- **Head-to-head `leanXMSS` vs. `leanSPHINCS` and $k$-ary recursion** (`leanvm-bench --prover experimental`, quiet devbox at load average 3.1 to 8.5, `b813e679`): `leanXMSS` costs ~523 VM cycles per signature against ~5,481 for `leanSPHINCS` (10.5× fewer cycles; 1,556 B signature, 32 B public key, 12.2 µs native verify on Mac), reaching **7,290 signatures/s** on 16 threads (**7,536/s** on 32 threads) at **6.2× lower memory**. In-circuit recursion (`guests/lean_ethereum.py`, `MAX_RECURSIONS = 16`) folds up to 16 child proofs into one ~248–299 KiB proof in under 0.83 s, removing the monolithic RAM ceiling at 2.0% (`leanSPHINCS`) to 6.9% (`leanXMSS`) extra prover CPU:

| Workload (`leanvm-bench`, experimental prover) | Threads | VM cycles | Prove | Peak memory | Proof size | Verify | Throughput |
|---|---:|---:|---:|---:|---:|---:|---:|
| Leaf: `256` `leanXMSS` (rate 1/2) | 16 | 149,866 | 0.065 s | 0.94 GiB | 245.1 KiB | 6.8 ms | 3,953 sig/s |
| Leaf: `1,024` `leanXMSS` (rate 1/2) | 16 | 549,751 | 0.166 s | 2.20 GiB | 274.4 KiB | 10.2 ms | 6,162 sig/s |
| Leaf: `4,096` `leanXMSS` (rate 1/2) | 16 | 2,149,779 | 0.583 s | 7.47 GiB | 295.1 KiB | 7.9 ms | 7,031 sig/s |
| Leaf: `4,096` `leanXMSS` (rate 1/4) | 16 | 2,149,779 | 0.697 s | 9.06 GiB | 211.2 KiB | 7.5 ms | 5,874 sig/s |
| Leaf: `4,096` `leanXMSS` (rate 1/2) | 32 | 2,149,779 | 0.544 s | 7.59 GiB | 295.1 KiB | 8.3 ms | **7,536 sig/s** |
| Leaf: `8,192` `leanXMSS` (rate 1/2) | 16 | 4,283,532 | 1.124 s | 14.05 GiB | 315.2 KiB | 8.3 ms | 7,290 sig/s |
| Leaf: `16,384` `leanXMSS` (rate 1/2) | 16 | 8,550,276 | 2.452 s | 28.01 GiB | 326.8 KiB | 10.2 ms | 6,683 sig/s |
| Leaf ref: `1,024` `leanSPHINCS` (rate 1/2) | 16 | 5,612,934 | 1.064 s | 11.25 GiB | 326.9 KiB | 7.7 ms | 962 sig/s |
| Leaf ref: `1,024` `leanSPHINCS` (rate 1/4) | 16 | 5,612,934 | 1.475 s | 7.53 GiB | 234.9 KiB | 7.7 ms | 694 sig/s |
| Recursion `2→1` × `1,024 leanSPHINCS` (2,048 sigs, merge step only) | 16 | 393,613 | 0.085 s | 0.81 GiB (7.53 GiB leaf) | 247.6 KiB | 10.2 ms | 674 sig/s e2e |
| Recursion `4→1` × `1,024 leanSPHINCS` (4,096 sigs, merge step only) | 16 | 770,353 | 0.143 s | 1.26 GiB (7.53 GiB leaf) | 257.4 KiB | 12.6 ms | 678 sig/s e2e |
| Recursion `8→1` × `1,024 leanSPHINCS` (8,192 sigs, merge step only) | 16 | 1,524,038 | 0.252 s | 2.24 GiB (7.53 GiB leaf) | 266.0 KiB | 10.4 ms | 680 sig/s e2e |
| Recursion `16→1` × `1,024 leanSPHINCS` (16,384 sigs, merge step only) | 16 | 3,031,236 | 0.482 s | 4.16 GiB (7.53 GiB leaf) | 277.7 KiB | 12.9 ms | 680 sig/s e2e |
| Recursion `16→1` × `4,096 leanXMSS` (**65,536 sigs**, merge step only) | 16 | 4,091,359 | 0.823 s | 7.58 GiB (9.06 GiB leaf) | 298.8 KiB | 17.1 ms | **5,473 sig/s e2e** |

- **Streaming L1 batch closing lag (computed from the measured leaf and merge times):** when leaves are proved continuously as L2 blocks arrive and internal `16→1` nodes fold eagerly, the end-of-batch lag after the final L2 block is `T_last_leaf + depth × T_merge`: **~1.5 to 2.0 s** at depth 1 (up to 16,384 `leanSPHINCS` or 65,536 `leanXMSS` signatures) and **~2.35 to 2.45 s** at depth 2 ($16^2 = 256$ leaves: up to 262,144 `leanSPHINCS` or 1,048,576 `leanXMSS` signatures in one ~280–300 KiB root proof). A 1-minute or multi-minute L1 DA window therefore absorbs traffic spikes and scales linearly across stateless leaf-prover workers without raising peak memory per worker above 7.5–9.1 GiB.
- Against native verification (105 µs per signature on one thread): a warm proof wins on one thread from at
  least 128 signatures (1.9 times) and by 53 times at 4,096. Against native verification on all 32 threads
  it loses at 128 and wins by 3.7 times at 4,096; the crossover was not located.
- A verifier process pays about 0.46 to 0.49 s once, to compile the aggregation program, before its first
  verification.
- Trading prover time for size: the largest inverse rate cut the proof by 46% (312 KB to 169 KB at 512
  signatures) for about 2.7 times the proving time (1.78 s against 0.67 s, the slower figure at high load).

On real devnet blocks, with `base-pq-aggregator` proving the blocks of the 96 TPS leanSPHINCS run (blocks
847 to 1,087, 48 seconds of chain time):

| Windowing | Signatures | Signature bytes | Proofs | Proof bytes | Prove time | Slowest window |
|---|---|---|---|---|---|---|
| 2-second windows (10 blocks) | 2,894 | 22.4 MB | 17 | 4.58 MB | 1.62 ms per signature | 661 ms to prove, 21.7 ms to verify |
| Whole range, split into leaves, not merged | 2,894 | 22.4 MB | several | 3.60 MB | 4.44 s in total | 120.7 ms to verify all leaves |

Every proof was verified against claims recomputed from the blocks.

Following the live chain (`follow` mode, 2-second windows) while a leanSPHINCS load of 84 transactions per
second ran for 60 seconds. The prover was pinned to 16 of the 32 threads and the load generator's signing
used the others, on a machine already at a load average above 150, so proving was about three times slower
than in isolation (4.5 ms per signature):

| Measure | Value |
|---|---|
| Signatures proven | 6,317 in 37 windows, at most 200 per window |
| Lag: proof verified, minus the timestamp of the window's last block | p50 0.87 s, p90 1.14 s, max 2.32 s |
| The slowest window | the first one, which paid the one-time program compilation |
| Queue of unproven blocks | 12 at the start, 4 at the end; it did not grow |
| Signature bytes replaced | 48.9 MB by 10.1 MB of proofs (small windows: about 170 signatures per proof) |
| L1 bytes per leanSPHINCS transaction, computed | 7,875 raw, 1,736 with these proofs |

The lag stayed near one second. This shows stability at a rate the load generator could reach, not the
prover's ceiling; the ceiling is the 584 to 973 signatures per second measured above. The tool's own
`queue_growing` flag reported true for this run although the queue shrank from 12 to 4 over it: the flag
looks only at the last few windows, where the queue ticked up, so read the queue figures instead.

## 8. Seed-ownership recovery proof

RISC Zero 3.1.0 succinct receipt, CPU prover. Source:
[reports/seed-recovery-zk.md](reports/seed-recovery-zk.md).

| Statement | Cycles | Prove | Peak memory | Proof bytes | Verify |
|---|---|---|---|---|---|
| BIP-32 seed to address (5 derivation steps), Mac under heavy load | 937,874 | 156 s and 189 s | 4.0 to 5.1 GiB | 223,046 | 13.2 ms |
| The same, devbox, 32 threads (load 11 to 25, noisy) | 937,874 | 51.7 s and 54.8 s | 9.4 GiB | 223,046 | 15.5 ms |
| The same without the secp256k1 precompile, devbox | 13,876,405 | 844 s | 9.4 GiB | 223,046 | n/a |
| BIP-39 mnemonic to address | 63,664,409 | estimated 55 minutes on the devbox, 2.5 to 3 hours on the Mac; not run | n/a | n/a | n/a |
| Folding two proofs into one | 32,152 | 59 s | 1.5 GiB | 223,046 | 14.8 ms |

## 9. Storage

Raw bytes per day are computed from transaction sizes at 100 TPS. Measured figures are builder static-file
growth over a run divided by transfers confirmed in it (the follower agrees within 0.1%; the database grew by
less than 1 MB per run). Static files are not compressed, so a transaction costs about its raw size: 3,819
transaction-file bytes per 3,832-byte ML-DSA-44 transfer in the one new run without backlog from a previous run.

| Transfer | Raw bytes | Raw bytes per day at 100 TPS (computed) | Static files per day at 100 TPS (measured) |
|---|---:|---:|---:|
| EIP-1559 | 112 | 1.0 GB | n/a |
| named secp256k1 | 166 | 1.4 GB | 2.7 GB |
| Falcon-512, registered key | 770 | 6.7 GB | 8.1 GB |
| Falcon-512, full form | 1,667 | 14.4 GB | 15.9 GB |
| ML-DSA-44 | 3,832 | 33.1 GB | 33.8 GB |
| FAEST-128s | 4,198 | 36.3 GB | n/a |
| FAEST-128f | 5,302 | 45.8 GB | n/a |
| ML-DSA-65 | 5,361 | 46.3 GB | n/a |
| ML-DSA-87 | 7,319 | 63.2 GB | n/a |
| leanSPHINCS | 7,876 | 68.0 GB | 71 GB |
| SLH-DSA-SHA2-128s / SHAKE-128s | 7,988 | 69.0 GB | n/a |
| SLH-DSA-SHA2-128f / SHAKE-128f | 17,220 | 148.8 GB | n/a |
| leanSPHINCS, signatures pruned, one proof per 1,000 | 419 | about 3.6 GB | n/a |

### Follower catching up after a restart

The follower was stopped, 2,000 TPS of Falcon-512 transfers ran for 30 seconds without it, and it was
started again 246 blocks behind (about 60,000 Falcon-512 transactions, 100 MB). From container start it took
2.85 s to be importing new blocks at the head: 0.1 s for headers, 1.0 s for bodies, 1.25 s to execute, then
live blocks. Load average was high (116) because the load generator had just finished.
