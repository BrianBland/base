# Post-quantum Base prototype: measurements

Every number here was measured on this branch unless it is marked "computed". Sources are linked per section.
Recommendations that follow from them are in [REPORT.md](REPORT.md).

## Machines and caveats

| Name | Machine | Used for |
|---|---|---|
| devbox | AMD Ryzen AI Max+ 395, 16 cores / 32 threads, AVX-512, 125 GiB, Linux | benchmarks, the Docker devnet, load tests, aggregation |
| Mac | Apple M4 Max, 14 cores, 36 GB, macOS | builder-run benchmarks, the recovery prover, the browser |

- The devbox also runs a live Base mainnet node, and during the load tests another benchmark was running on
  it. Its 1-minute load average was 2 to 11 for the benchmarks and the aggregation sweep, and higher during
  the load tests. Treat load-test latencies as indicative.
- The Mac was heavily loaded throughout (load average 15 to 200). Mac timings are rough; sizes, gas and cycle
  counts do not depend on load.
- The load generator ran on the devbox itself, next to the devnet it was loading.

## 1. Signature operations

Criterion, release builds, two runs per machine where a range is shown. Sources:
`crates/common/pq/benches/pq_signatures.rs` (all schemes, `EpochXmss` and `ML-KEM-768`) and
`crates/common/precompiles/benches/pq_verify.rs` (precompile entry-point verification, see section 2).

| Operation | secp256k1 | Falcon-512 | leanSPHINCS | SLH-DSA-SHA2-128s | P-521 (classical) |
|---|---|---|---|---|---|
| Verify, devbox (secp256k1: recover) | 21.8 to 23.1 µs | 7.5 to 7.7 µs | 128.8 to 134.9 µs | 195.2 to 200 µs | 251 to 278 µs (`aws-lc-rs`); 828 µs (RustCrypto `p521`) |
| Verify, Mac | 17.1 µs | 13.3 µs | 119.4 µs | 524 µs | 218 µs (`aws-lc-rs`); 676 µs (RustCrypto `p521`) |
| Sign, devbox | 14.6 to 15.3 µs | 129.7 to 135.1 µs | 123.8 to 126.8 ms | 221.1 ms | 886.7 µs (`p521`) |
| Key generation, devbox | n/a | 2.51 to 2.56 ms | 65.8 to 67.7 ms | 24.8 ms | 399.1 µs (`p521`) |
| Address from public key, devbox | n/a | 1.6 µs | 0.24 µs | 0.24 µs | 0.24 µs |
| Signature bytes | 65 | 666 | 7,740 | 7,856 | 132 |
| Public key bytes in the transaction | 0 (recovered) | 897 (0 once registered) | 32 | 32 | 67 (compressed) |

- Falcon-512 verification is about 3 times cheaper than recovery on the devbox and only slightly cheaper on
  the Mac.
- SLH-DSA-SHA2-128s verification is one fixed signature; its time depends on the signature (section 2).
- Native builds verify P-521 with `aws-lc-rs` 1.17.3; browser and `no_std` builds use RustCrypto `p521`
  0.13.3. Both columns are standalone verification of a compressed key.

Consensus epoch-tree signing (`EpochXmss`, 1,024 SHA-256 WOTS+ leaves certified by a stateless root key, [SPEC section 7.1](SPEC.md#71-certified-ephemeral-xmss-epoch-trees-scheme_id--0x10)) and `ML-KEM-768` (`aws-lc-rs`, [SPEC section 7.2](SPEC.md#72-post-quantum-consensus-p2p-basepq-transport1-and-enr-locator)):

| Primitive / operation | devbox | Mac | Wire bytes |
|---|---|---|---|
| `EpochXmss` build 1,024-leaf tree (off critical path) | 89.2 ms | 251 ms | 32 B `epoch_root` + 32 B `pub_seed` |
| `EpochXmss` sign (Falcon-512 / leanSPHINCS / SLH-DSA root) | 46.4 / 46.4 / 46.6 µs | 129 / 129 / 135 µs | 4,144 / 10,353 / 10,469 B (incl. cert) |
| `EpochXmss` verify, certificate cached in LRU | 45.5 / 55.4 / 55.2 µs | 125 / 131 / 139 µs | — |
| `EpochXmss` verify, uncached (first block of epoch) | 50.9 / 170.5 / 231.3 µs | 136 / 209 / 663 µs | — |
| `ML-KEM-768` keygen / encapsulate / decapsulate | 11.3 / 11.1 / 12.8 µs | 10.5 / 10.4 / 9.0 µs | 1,184 B `ek`, 1,088 B `ct`, 32 B secret |

### Signature crate matrix

Every Rust implementation of each scheme, single-threaded unless noted, in the `pqsig-matrix` harness
(raw rows: [`reports/pqsig-matrix/`](reports/pqsig-matrix/)). Devbox: 32-thread Ryzen AI MAX+ 395 (Zen 5,
AVX-512 + SHA-NI), load 1.8–4.1, `THREADS=16`. "default" is how Base release binaries are built today (no
`target-cpu`); "native" adds `-C target-cpu=native`. Mac: Apple M4 Max, `-C target-cpu=native` plus the `sha2`/`sha3`
`asm` features, load 7.5–15. Gas is `3,000 × t_verify / t_ECRECOVER` on the devbox default build (`ECRECOVER`
21.8 µs); it is a time ratio, not the worst-case-chain price adopted for `0x…0203`. Before timing, every
implementation of a standard verified every other's signatures; PQClean/liboqs SPHINCS+ r3.1 and Falcon
round 3 are not wire-compatible with FIPS 205 / `fn-dsa` and are omitted here (they are in the raw rows).
`mach205` `ada2cd4` rows come from a later run: devbox `THREADS=28`, load 1.2–3.7; Mac `THREADS=14`, load 4.7–11.5.

| Scheme | Implementation | Sign p50, devbox default / native | Verify p50, devbox default / native | Sign / verify p50, Mac | Gas by time |
|---|---|---|---|---|---:|
| SLH-DSA-SHA2-128s | `fips205` 0.5.0 (Base before `651c902323`) | 198 / 192 ms | 186 / 193 µs | 122 ms / 121 µs (533 ms / 528 µs without `sha2/asm`) | 25,564 |
| SLH-DSA-SHA2-128s | `slh-dsa` 0.2.0 (Base verify and default signing) | **111** / 120 ms | **106** / 116 µs | 81 ms / 78 µs | 14,542 |
| SLH-DSA-SHA2-128s | `mach205` `ada2cd4`, 1 thread | **22.0** / 20.8 ms | **33.8** / 30.4 µs | 34.2 ms / 36.6 µs | 4,494 |
| SLH-DSA-SHA2-128s | `mach205`, 28 threads (Mac 14) / + top tree / + depth-2 cache | 1.16 / 1.03 / **0.91** ms | 33.5 µs | 3.43 / 3.66 / 2.84 ms | — |
| SLH-DSA-SHA2-128s | `mach205`, Metal GPU + 10 threads / + depth-2 cache / batch 16 per sig | — | — | 1.23 / **0.83** / 0.82 ms | — |
| SLH-DSA-SHA2-128f | `fips205` / `slh-dsa` / `mach205` 1 thread | 9.41 / 5.24 / 1.12 ms | 546 / 338 / 88.9 µs | 5.80 / 4.18 / 1.66 ms; 360 / 248 / 110 µs | 75,233 / 46,551 / 11,825 |
| SLH-DSA-SHA2-128f | `mach205`, 28 threads / + depth-5 cache | 85 / 75 µs | 90 µs | 388 / 342 µs | — |
| SLH-DSA-SHAKE-128s | `fips205` / `slh-dsa` | 990 / 555 ms (native 1,322 / 896) | 1,008 / 536 µs | 652 / 322 ms; 735 / 303 µs | 138,884 / 73,794 |
| SLH-DSA-SHAKE-128s | `mach205` 1 thread / 28 threads + depth-2 cache / Metal GPU + top tree | 65.3 ms / 2.71 ms / — | 113 µs | 118 ms / 12.7 ms / 2.16 ms; 132 µs | 15,022 |
| SLH-DSA-SHAKE-128f | `fips205` / `slh-dsa` | 47.0 / 26.8 ms | 2,738 / 1,585 µs | 30.8 / 15.4 ms; 1,770 / 884 µs | 377,155 / 218,240 |
| SLH-DSA-SHAKE-128f | `mach205` 1 thread / 28 threads + depth-5 cache | 3.36 ms / 210 µs | 237 µs | 5.79 ms / 796 µs; 365 µs | 31,453 |
| ML-DSA-44 | `aws-lc-rs` 1.19.0 | 48.5 / 48.4 µs | 17.3 / 16.9 µs | 34.9 / 12.3 µs | 2,386 |
| ML-DSA-44 | `libcrux-ml-dsa` 0.0.13 (`simd256` / `simd128`) | 48.9 / **30.8** µs | 23.7 / **13.6** µs | 65.2 / 22.0 µs | 3,258 |
| ML-DSA-44 | `pqcrypto-mldsa` 0.1.2 (PQClean AVX2 / NEON) | **31.6** / 31.8 µs | **14.9** / 15.2 µs | 42.3 / 16.1 µs | 2,057 |
| ML-DSA-44 | `fips204` 0.5.0 / `ml-dsa` 0.1.3 | 245 / 224 µs (native 103 / 126) | 72.5 / 65.8 µs (native 51.7 / 62.3) | 117 / 117 µs; 45.4 / 37.7 µs | 9,991 / 9,057 |
| ML-DSA-65 | `aws-lc-rs` / `libcrux` / `pqcrypto` | 74.9 / 84.8 / 54.4 µs (native libcrux 55.1) | 27.7 / 40.1 / 24.3 µs (native libcrux 20.5) | 54.5 / 113 / 71.0 µs; 20.4 / 36.3 / 26.7 µs | 3,813 / 5,524 / 3,342 |
| ML-DSA-87 | `aws-lc-rs` / `libcrux` / `pqcrypto` | 96.6 / 110 / 66.6 µs (native libcrux 72.4) | 44.1 / 65.1 / 37.8 µs (native libcrux 31.4) | 73.7 / 143 / 88.8 µs; 34.2 / 59.0 / 43.5 µs | 6,077 / 8,961 / 5,212 |
| Falcon-512 | `fn-dsa` 0.4.0 (Base; runtime AVX2) | 127 / 119 µs | 10.1 / 9.6 µs | 110 µs / 14.0 µs | 1,391 |
| leanSPHINCS | `lean_sphincs` leanVM `b813e67` | 128 / **101** ms | 125 / **103** µs | 88 ms / 86.5 µs | 17,273 |

- **SLH-DSA-SHA2-128s:** `slh-dsa` 0.2 signs and verifies **1.76–1.78× faster** than `fips205` on the devbox and
  1.5× on the Mac, and produces byte-identical keys and deterministic signatures. `mach205` `ada2cd4` (runtime
  AVX-512 + SHA-NI on x86, ARMv8 SHA-2/SHA-3 + Metal on Apple) is **5.0× faster than `slh-dsa` single-threaded on
  the devbox** (22.0 ms sign, 33.8 µs verify, 4,494 gas by time), signs in 0.91 ms on 28 devbox threads and
  0.83 ms with the M4 Max GPU, and verifies within 1.6× of `ECRECOVER`. Every `mach205` mode interoperates with
  `fips205` and `slh-dsa`. The `5afbfa0` release measured earlier ran 77 ms / 78 µs on the devbox.
- **`fips205` needs `sha2/asm` on aarch64**: without it, `sha2` 0.10 uses software SHA-256 there (4.3× slower). On
  x86 `sha2` detects SHA-NI at runtime, so the `asm` feature changes nothing.
- **`-C target-cpu=native` is not a free win on Zen 5.** It speeds up compile-time-SIMD code (`fips204` 2.4×,
  `libcrux-ml-dsa` 1.6× because `simd256` only engages when AVX2 is enabled at compile time, leanSPHINCS 1.27×)
  but slows hash-bound SLH-DSA (`slh-dsa` SHA2 8%, SHAKE 61%; `fips205` SHAKE 34%). Runtime-dispatching crates
  (`aws-lc-rs`, `pqcrypto-*`, `fn-dsa`, `sha2`) are unaffected. On the Mac the default target already enables NEON,
  SHA-2 and SHA-3, so it has no effect.
- **ML-DSA:** `pqcrypto-mldsa` (PQClean AVX2) and `aws-lc-rs` are fastest in a default build (≤ 17.3 µs verify for
  ML-DSA-44, under `ECRECOVER`); `libcrux-ml-dsa` leads only with `target-cpu=native`. `aws-lc-rs` is the one
  backed by a FIPS 140-3 validated module.
- **Falcon-512:** no faster implementation exists in Base's format; `fn-dsa` 0.4 is the only crate implementing the
  pre-standard FN-DSA encoding (FIPS 206 is unpublished), and PQClean/liboqs Falcon round 3 sign at the same speed.

In a browser (WebAssembly build of the same crates, headless Chrome on the Mac, one sample each):

| Operation | secp256k1 | Falcon-512 | leanSPHINCS |
|---|---|---|---|
| Key generation | 3.6 ms | 6.6 ms | 61 ms |
| Sign | 1.5 ms | 3.2 ms | 127 ms |
| Verify | 1.1 ms | 0.2 ms | 0.4 ms |

The playground's M-of-N tab signed a P-521 owner's share in 3.6 ms, Falcon-512 + P-521 in 6.4 ms and
Falcon-512 + SLH-DSA-SHA2-128s in 697 ms ([devnet run](reports/devnet-e2e-all-schemes.md#playground-in-a-browser)).

<a id="2-verify-precompiles-and-suggested-gas"></a>

## 2. Verify precompiles and adopted gas

Criterion on the precompile entry point with valid inputs, `ECRECOVER` measured in the same runs. Gas by
time is `3,000 × t / t_ECRECOVER`. Source: `crates/common/precompiles/benches/pq_verify.rs`.

### Precompile verification and adopted gas

| Precompile | devbox | Mac | Gas by time, devbox | Gas by time, Mac | Adopted gas |
|---|---|---|---|---|---|
| `ECRECOVER` | 22.8 to 23.9 µs | 16.3 to 19.5 µs | 3,000 | 3,000 | 3,000 (existing) |
| `P256VERIFY` | 131.9 to 133.1 µs | 172.6 µs | n/a | n/a | 6,900 (existing) |
| Falcon-512 (`0x…0201`) | 7.59 to 7.63 µs | 20.9 µs | 985 | 3,220 | **3,000** |
| leanSPHINCS (`0x…0202`) | 128.5 to 130.9 µs | 87.7 to 100.4 µs | 16,800 to 17,200 | 15,450 to 16,100 | **17,000** |
| SLH-DSA-SHA2-128s (`0x…0203`), one fixed signature | 198 to 200 µs | 524 µs | 26,200 | 96,100 | |
| SLH-DSA-SHA2-128s (`0x…0203`), worst case (computed) | | | 46,700 | 171,400 | **175,000** |
| P-521 (`0x…0205`, `aws-lc-rs`) | 252 to 254 µs | 216 to 217 µs | 31,600 to 32,700 | 39,500 to 39,900 | **40,000** |

- **Prices follow the slower machine.** Falcon-512 stays at `ECRECOVER` parity: about 1,000 would be
  justified on the devbox alone. By the `P256VERIFY` precedent (6,900 for the time leanSPHINCS takes)
  leanSPHINCS would be about 6,800 and Falcon-512 about 400; the `ECRECOVER` anchor is the conservative one.
- **SLH-DSA worst case, a factor of 1.78.** Verification walks 35 hash chains at each of 7 layers, and how
  far it walks depends on the data: about 270 chain hashes per layer on average and at most 510. With the
  fixed hashes that is about 2,143 hashes on average and 3,823 at most, a factor of 1.78 applied to the
  measured time. It is computed, not measured: reaching it needs hash outputs nobody can choose, but an
  invalid signature can be ground part of the way there and the precompile does the work before it fails.
  The adopted price adds about 2% for not knowing where the one benchmarked signature sits around the
  average. SLH-DSA is 2.6 times slower on the Mac than on the devbox, the reverse of leanSPHINCS; not
  investigated.
- **P-521 verifier.** `aws-lc-rs` 1.17.3 replaced RustCrypto `p521` on native builds (828 µs to 252 µs
  standalone on the devbox; OpenSSL 3.6 / 4.0 was also tested at 305 µs). The same accept and reject rules
  are enforced before either library is called, and the two are compared on Wycheproof vectors and on
  mutated generated signatures.
- Whether leanSPHINCS verification time depends on the data was not checked.
- Keccak-256 of the precompile inputs, for scale: 2.66 to 2.69 µs for 1,595 bytes and 12.7 to 12.9 µs for
  7,804 bytes on the devbox.

### Transaction authentication intrinsic gas

Transaction authentication ([SPEC section 3](SPEC.md#intrinsic-gas)) charges the scheme's verification gas,
2,100, and 16 gas per byte of the auth blob. The per-byte charge dominates.

| Authentication | Auth blob bytes | Verification | Reads | Per-byte charge | Total | Against secp256k1 |
|---|---|---|---|---|---|---|
| secp256k1 | 65 (not metered) | 3,000 | 2,100 | 0 | 5,100 | 1× |
| Falcon-512, full form | 1,583 | 3,000 | 2,100 | 25,328 | 30,428 | 6.0× |
| Falcon-512, registered key | 686 | 3,000 | 2,100 + 2,700 key load | 10,976 | 18,776 | 3.7× |
| leanSPHINCS | 7,792 | 17,000 | 2,100 | 124,672 | 143,772 | 28× |
| SLH-DSA-SHA2-128s | 7,908 | 175,000 | 2,100 | 126,528 | 303,628 | 60× |
| P-521 (classical) | 219 | 40,000 | 2,100 | 3,504 | 45,604 | 8.9× |
| 2-of-2, secp256k1 + Falcon-512 | 1,763 | 6,000 | 4,200 | 28,208 | 38,408 | 7.5× |
| 2-of-2, secp256k1 + leanSPHINCS | 7,972 | 20,000 | 4,200 | 127,552 | 151,752 | 30× |

Configurable accounts pay one more cold storage read (2,100), of the stored configuration hash, and 20,000
more at configuration version 0.

Stateful and proof operations:

| Operation | Measured | Adopted gas |
|---|---|---|
| Register a Falcon-512 key (`0x…aa05`), new entry | one new account and an 899-byte code deposit | 204,800 (2,600 if already registered) |
| Configurable account: first-use write of the configuration hash | one new storage slot | 20,000 |
| Configurable account: read of the configuration hash | one cold storage read | 2,100 |
| Seed-ownership recovery proof verification | 13.2 ms (Mac, load about 150) | 1,800,000 (provisional), plus 16 per byte of a 223 KB proof: about 5.4 million in total |
| Aggregate proof verification, if it were charged onchain | 7.4 to 9.0 ms for 1 to 4,096 signatures | not charged; by time about 1.0 to 1.2 million per proof, about 1,200 per signature at 1,000 per proof |

## 3. Transactions on the devnet

Receipts from `base-pq e2e` and `base-pq tripwire` on the Docker devnet (release build, 200 ms blocks, `leanSPHINCS` `EpochXmss` sequencer and required `/base/pq-transport/1` P2P at `0f13ce435d`, after final gas repricing). The system-owner row (†) is from the earlier [Falcon-512 sequencer run](reports/devnet-e2e-falcon-sequencer.md) before repricing (`leanSPHINCS` verify at 6,000). Base bills the declared gas limit, so `gas_used` reflects the runner's Tightly estimated gas limit.

| Operation | Gas used | Transaction bytes | Auth bytes |
|---|---|---|---|
| EIP-1559 transfer | 25,200 | 112 | 65 |
| Base transaction, bare secp256k1 | 26,820 | 122 | 65 |
| Falcon-512 transfer, full form | 52,148 | 1,662 | 1,583 |
| Falcon-512 transfer, registered key | 40,496 | 765 | 686 |
| Falcon-512 key registration | 265,172 | 2,699 | 1,583 |
| leanSPHINCS transfer | 165,492 | 7,872 | 7,792 |
| SLH-DSA-SHA2-128s transfer | 325,348 | 7,988 | 7,908 |
| P-521 transfer | 67,324 | 298 | 219 |
| secp256k1 sender, Falcon-512 payer | 59,848 | 1,728 | 65 + 1,583 |
| secp256k1 sender, Falcon-512 payer, registered key | 48,196 | 831 | 65 + 686 |
| secp256k1 sender, leanSPHINCS payer | 173,192 | 7,937 | 65 + 7,792 |
| secp256k1 sender, SLH-DSA-SHA2-128s payer | 333,048 | 8,053 | 65 + 7,908 |
| secp256k1 sender, P-521 payer | 75,024 | 363 | 65 + 219 |
| Native 2-of-2 transfer, secp256k1 + Falcon-512 | 60,128 | 1,842 | 1,763 |
| Native 2-of-2 transfer, secp256k1 + Falcon-512, first (stores the configuration hash) | 80,128 | 1,843 | 1,763 |
| Native 2-of-2 `updateConfig`, secp256k1 + Falcon-512 | 126,564 | 2,239 | 1,763 |
| Native 2-of-2 transfer, secp256k1 + leanSPHINCS (first / subsequent) | 193,472 / 173,472 | 8,052 | 7,972 |
| Native 2-of-2 `updateConfig`, secp256k1 + leanSPHINCS | 239,908 | 8,448 | 7,972 |
| 2-of-3 (Falcon-512, SLH-DSA, P-521), Falcon-512 + P-521 | 119,976 | 2,021 | 1941 |
| 2-of-3, Falcon-512 + SLH-DSA-SHA2-128s | 378,016 | 9,711 | 9,631 |
| 2-of-3, SLH-DSA-SHA2-128s + P-521 | 393,176 | 8,346 | 8,266 |
| Weighted 2-1-1 account, heavy owner alone | 52,104 | 277 | 199 |
| Solidity 2-of-2 deployment | 946,088 | 4,249 | n/a |
| Solidity 2-of-2 `execute`, Falcon-512 | 116,271 | 2,136 | n/a |
| Solidity 2-of-2 `execute`, leanSPHINCS | 409,760 | 8,312 | n/a |
| `ActivationRegistry.activate(Secp256k1Tripwire)`, leanSPHINCS admin | 259,228 | 7,911 | 7,792 |
| leanSPHINCS system owner calling `SequencerFeeVault.setRecipient` † | 348,084 | 7,911 | 7,792 |

The pool rejected, as it should: a corrupted signature of every scheme; a signature-only Falcon-512
transfer before registration; a 2-of-3 with one signature ("signer weights do not reach the threshold");
a 2-of-3 with all three and a weighted account's heavy plus light owner ("superfluous signature"); and the
old configuration after `updateConfig`.

The native 2-of-2 costs about half the gas of the contract for Falcon-512 and about 40% for leanSPHINCS.
`eth_estimateGas` for a bare call to each verify precompile returned 84,244 (Falcon-512, 1,595 bytes of calldata), 334,794 (leanSPHINCS, 7,804 bytes), 339,622 (SLH-DSA-SHA2-128s, 7,920 bytes) and 65,126 (P-521, 231 bytes): for the PQ schemes calldata, not verification, is the cost.

## 4. L1 data

Production batcher path in the in-memory harness: single batches, Brotli quality 9, 100 distinct transfers
per batch. Source: [reports/da-measurements.md](reports/da-measurements.md). Aggregated rows are computed
from these figures and the proof sizes in section 7, with one 290 KB proof per batch.

| Transaction | Raw bytes | Bytes posted to L1 | Against EIP-1559 | Per 130,020-byte blob | Transactions per second at 6 / 14 / 21 blobs per 12 s | Method |
|---|---|---|---|---|---|---|
| EIP-1559 transfer | 112 | 88.6 | 1× | 1,467 | 734 / 1,712 / 2,568 | measured |
| Base transaction, bare secp256k1 | 123 | 87.7 | 1× | 1,482 | 741 / 1,729 / 2,594 | measured |
| Base transaction, named secp256k1 | 163 | 109.1 | 1.2× | 1,192 | 596 / 1,391 / 2,086 | measured |
| Falcon-512 sender, full form | 1,663 | 1,600.3 | 18× | 81 | 41 / 95 / 142 | measured |
| Falcon-512 sender, registered key | 766 | 704 | 7.9× | 185 | 92 / 215 / 323 | measured at `1853b2a25c` |
| secp256k1 sender + Falcon-512 payer | 1,729 | 1,665.4 | 19× | 78 | 39 / 91 / 137 | measured |
| leanSPHINCS sender | 7,872 | 7,875.9 | 89× | 16.5 | 8 / 19 / 29 | measured |
| leanSPHINCS, one proof per 100 signatures | n/a | 3,029 | 34× | 42.9 | 21 / 50 / 75 | computed |
| leanSPHINCS, one proof per 1,000 signatures | n/a | 419 | 4.7× | 310 | 155 / 362 / 543 | computed |
| leanSPHINCS, one proof per 10,000 signatures | n/a | 158 | 1.8× | 823 | 411 / 960 / 1,440 | computed |

PQ keys and signatures do not compress at all.

## 5. Unsafe block signing and consensus P2P

Envelope sizes are from the builder's unit measurements; timings from section 1; propagation from the devnet.

| Sequencer key | Extra bytes per gossiped block against today's envelope (after snappy) | Sign | Verify |
|---|---|---|---|
| secp256k1 on the new envelope | 1 (0) | 15 µs | 23 µs |
| Falcon-512 (`v5` direct) | 1,499 (1,567) | 131.5 µs | 7.5 µs |
| leanSPHINCS (`v5` direct) | 7,708 (8,243) | 123.8 ms | 128.8 µs |
| `EpochXmss` (`v5` tag `0x10`), Falcon-512 root | 4,079 (raw) | **46.4 µs** | 45.5 µs (cached) / 50.9 µs (uncached) |
| `EpochXmss` (`v5` tag `0x10`), leanSPHINCS root | 10,288 (raw) | **46.4 µs** | 55.4 µs (cached) / 170.5 µs (uncached) |
| `EpochXmss` (`v5` tag `0x10`), SLH-DSA-SHA2-128s root | 10,404 (raw) | **46.6 µs** | 55.2 µs (cached) / 231.3 µs (uncached) |

When the follower saw each block, relative to the block's own timestamp (a negative number means before
it; blocks are sealed about 185 ms ahead). Source: follower logs on the devnet, 150 to 220 blocks per row.

| Chain load | Falcon-512 sequencer, p50 / p99 | leanSPHINCS sequencer, p50 / p99 |
|---|---|---|
| Idle | n/a | −65 ms / −44 ms |
| 1,000 secp256k1 TPS | −184 ms / −179 ms | −53 ms / −24 ms |
| 2,000 Falcon-512 TPS | −174 ms / −169 ms | −46 ms / +60 ms |
| 50 leanSPHINCS TPS, with the load generator's signing competing for the same CPUs | −190 ms / +563 ms | **+1,107 ms / +7,030 ms** |

A leanSPHINCS sequencer delivers every block about 130 ms later than a Falcon-512 one, which is its signing
time, and signing uses about 64% of each 200 ms slot on one thread. When something else took CPU from that
thread, signing fell behind the block rate and the delay grew to seconds. The competing load was this
test's own load generator on the same machine, so the size of the effect is specific to this setup; the
thin margin is not.

Certified ephemeral `EpochXmss` signing (`--p2p.sequencer.pq-epoch`) removes that bottleneck for hash-only roots: each 1,024-leaf tree builds in 89 ms on a background thread at 50% usage while per-block signing drops from 124–221 ms to **46 µs** (faster than direct Falcon-512). On the Phase 4 devnet (`L2_PQ_SEQUENCER_SCHEME=leansphincs L2_PQ_SEQUENCER_EPOCH=1 L2_PQ_P2P_SCHEME=leansphincs L2_PQ_P2P_REQUIRED=1`), consensus peers authenticated over `/base/pq-transport/1` (`Noise_XX_25519 + ML-KEM-768 + ChaCha20-Poly1305`, 194-byte IPv4 / 209-byte IPv6 ENR with the 33-byte `"pq"` locator, well under the 300-byte ENR v4 limit) and held 0.20 s block intervals with zero follower lag across all 334 blocks of the 69-step end-to-end suite.

## 6. Load on the devnet

Docker devnet on the devbox, release build, 200 ms blocks, 30-second runs, L2 gas limit 400,000,000 so runs
are not gas-bound. Latency is submission to inclusion as seen by the load generator; build timings are the
builder's own metrics. Every transaction offered was eventually confirmed in every unthrottled run.

### Throughput and ceiling, batcher data throttle disabled

| Workload | Highest rate kept up with | Plateau when offered more | Transactions per block at the ceiling | Limit |
|---|---|---|---|---|
| named secp256k1 | 3,000 TPS (highest offered) | not reached | 10,000 (computed from the footprint) | not reached |
| Falcon-512, full form | 1,998 TPS at 2,000 offered | 3,615 TPS at 4,000 and 6,000 offered | 723 | data-availability footprint |
| Falcon-512, registered key | 7,947 TPS at 8,000 offered | 8,176 TPS at 10,000 offered | 1,644 | data-availability footprint |
| native 2-of-2, secp256k1 + Falcon-512 | 499 TPS (only rate run) | not measured | not measured | not measured |
| leanSPHINCS | 99 TPS at 100 offered | not measured | 148 (computed from the footprint) | the load generator's signing, 127 ms per transaction |
| SLH-DSA-SHA2-128s, signed with `mach205` | 690 TPS at 700 offered | 699 TPS at 1,000 offered; 762–769 TPS at 1,200–2,400 offered with the footprint scalar lowered to 100 | about 147 (computed from the footprint) | the load generator's signing on the same machine, 760–840 transactions per second |

All runs. Achieved rate with the offered rate in brackets where they differ; build is p50 / p99, with
execution p50 in brackets where recorded.

| Workload | Sequencer | Achieved (offered) | Latency p50 / p99 | Transactions per block, p50 | Block build | Block-to-block p99 / max | Block bytes, mean / max | Run |
|---|---|---|---|---|---|---|---|---|
| named secp256k1 | Falcon-512 | 1,000 TPS | 201 / 218 ms | n/a | 11.5 ms (7.6 ms) | n/a | 29 KB / 43 KB | matrix |
| named secp256k1 | Falcon-512 | 3,000 TPS | 148 / 212 ms | n/a | 25.3 ms (19.6 ms) | n/a | 73 KB / 128 KB | matrix |
| named secp256k1 | Falcon-512 | 3,000 TPS | 201 / 242 ms | 599 | 27.9 / 35.8 ms | 210 / 233 ms | n/a / 122 KB | `c90fe07a83` |
| named secp256k1 | leanSPHINCS | 998 TPS | 150 / 211 ms | n/a | 11.2 ms (7.5 ms) | n/a | 29 KB / 43 KB | matrix |
| Falcon-512, full form | Falcon-512 | 1,000 TPS | 138 / 201 ms | n/a | 8.5 ms (4.4 ms) | n/a | 280 KB / 448 KB | matrix |
| Falcon-512, full form | Falcon-512 | 2,000 TPS | 210 / 227 ms | n/a | 14.8 ms (8.2 ms) | n/a | 458 KB / 801 KB | matrix |
| Falcon-512, full form | Falcon-512 | 1,998 TPS (2,000) | 203 / 231 ms | 399 | 15.2 / 23.2 ms | 208 / 229 ms | n/a / 978 KB | `c90fe07a83` |
| Falcon-512, full form | Falcon-512 | 1,997 TPS (2,000) | 134 / 211 ms | 399 | 14.3 / 17.3 ms | 204 / 219 ms | 666 KB / 717 KB | `fd2643507e` |
| Falcon-512, full form | Falcon-512 | 3,613 TPS (4,000) | 422 ms / 5.8 s | 722 | 19.7 / 32.9 ms | 214 / 235 ms | n/a / 1,209 KB | `c90fe07a83` |
| Falcon-512, full form | Falcon-512 | 3,615 TPS (6,000) | 590 ms / 13.0 s | 722 | 20.4 / 34.8 ms | 214 / 247 ms | n/a / 1,209 KB | `c90fe07a83` |
| Falcon-512, full form | leanSPHINCS | 999 TPS | 126 / 201 ms | n/a | 8.5 ms (4.4 ms) | n/a | 279 KB / 510 KB | matrix |
| Falcon-512, full form | leanSPHINCS | 1,997 TPS | 200 / 237 ms | n/a | 16.0 ms (9.5 ms) | n/a | 457 KB / 781 KB | matrix |
| Falcon-512, registered key | Falcon-512 | 1,997 TPS (2,000) | 130 / 201 ms | 400 | 14.8 / 17.1 ms | 205 / 302 ms | 294 KB / 387 KB | `fd2643507e` |
| Falcon-512, registered key | Falcon-512 | 3,995 TPS (4,000) | 196 / 220 ms | 799 | 25.6 / 30.6 ms | 209 / 241 ms | 579 KB / 711 KB | `fd2643507e` |
| Falcon-512, registered key | Falcon-512 | 5,996 TPS (6,000) | 210 / 231 ms | 1,199 | 37.1 / 44.6 ms | 207 / 253 ms | 857 KB / 1,243 KB | `fd2643507e` |
| Falcon-512, registered key | Falcon-512 | 7,947 TPS (8,000) | 199 ms / 1.05 s | 1,470 | 47.0 / 67.2 ms | 224 / 303 ms | 1,115 KB / 1,271 KB | `fd2643507e` |
| Falcon-512, registered key | Falcon-512 | 8,176 TPS (10,000) | 379 ms / 7.2 s | 1,640 | 44.5 / 64.2 ms | 227 / 247 ms | 1,186 KB / 1,271 KB | `fd2643507e` |
| native 2-of-2, secp256k1 + Falcon-512 | Falcon-512 | 499 TPS | 199 / 250 ms | n/a | n/a | n/a | n/a | matrix |
| leanSPHINCS | Falcon-512 | 50 TPS | 114 / 218 ms | n/a | n/a | n/a | 58 KB / 119 KB | matrix |
| leanSPHINCS | Falcon-512 | 96 TPS | 181 / 305 ms | n/a | n/a | n/a | 104 KB / 805 KB | matrix |
| leanSPHINCS | Falcon-512 | 99 TPS (100) | 195 / 316 ms | n/a | n/a | 267 / 302 ms | n/a / 821 KB | `c90fe07a83` |
| leanSPHINCS | leanSPHINCS | 50 TPS | 116 / 230 ms | n/a | n/a | n/a | 58 KB / 127 KB | matrix |

- **The ceiling is the data-availability footprint, not CPU.** Each block's footprint (the estimated
  compressed size of its transactions times a scalar, 400 here, the default) may not exceed the block gas
  limit. A full block of full-form Falcon-512 transfers had 723 of them and a footprint of 399,764,400;
  one of registered-key transfers carried 399,841,600. Building took 20 ms of the 200 ms slot at the first
  ceiling and 47 ms at the median (67 ms at p99) near the second, about a quarter of the slot.
- Past the ceiling the excess queued and was all included later; nothing was dropped in these 30-second
  runs. Block-to-block time stayed at 200 ms at the median in every run.
- Blocks at either Falcon-512 ceiling are about 1.2 MB every 200 ms. Bytes per transaction in blocks are
  1,668 for the full form and 777 with a registered key.
- At equal rates, blocks of Falcon-512 transfers built faster than blocks of secp256k1 transfers (8.5 ms
  against 11.5 ms at 1,000 TPS).
- The leanSPHINCS rows are limited by the load generator, which reached 94 to 99 signatures per second.
  Its signing competed with the node for CPU, which is why the 96 and 99 TPS rows show higher latency and
  block-to-block p99 of 267 to 273 ms, against 204 to 217 ms elsewhere.
- Run "matrix" is the first load matrix, under both sequencer keys; `c90fe07a83` and `fd2643507e` are the
  ceiling runs, at load average 3 to 14. L1 fell far behind in every run (for example 693 of 3,725 blocks
  safe), because this devnet posts one blob per L1 block.

### SLH-DSA-SHA2-128s with `mach205` signing

`651c902323`, Falcon-512 sequencer, batcher data throttle disabled, 400M gas limit, 30-second runs, every
transfer carrying its 32-byte key and 7,856-byte signature (360,000 gas declared, 303,628 of it authentication).
The node verifies with `slh-dsa` 0.2; the load generator signs with `mach205` `ada2cd4` on all 32 threads of the
same machine, which also ran a Base mainnet node (load average 5 to 250 during the runs).

| Footprint scalar | Offered | Achieved | Load generator signing | Latency p50 / p99 | Confirmed |
|---|---|---|---|---|---|
| 400 (default) | 200 TPS | 199.9 TPS | 844 tx/s | 132 / 232 ms | 5,997 / 5,997 |
| 400 | 400 TPS | 399.2 TPS | 833 tx/s | 150 / 268 ms | 11,418 / 11,418 |
| 400 | 700 TPS | 690.3 TPS | 771 tx/s | 200 / 617 ms | 17,534 / 17,583 |
| 400 | 1,000 TPS | 699.4 TPS | 761 tx/s | 283 ms / 11.5 s | 21,402 / 21,717 |
| 100 | 1,200 TPS | 762.0 TPS | 763 tx/s | 343 / 427 ms | 22,860 / 22,860 |
| 100 | 1,600 TPS | 762.7 TPS | 766 tx/s | 377 / 515 ms | 22,880 / 22,880 |
| 100 | 2,400 TPS | 769.1 TPS | 774 tx/s | 481 / 637 ms | 22,920 / 22,920 |

- **The chain kept up with everything the load generator could sign.** At the default scalar the footprint
  allows about 147 of these transfers per block (735 TPS), and the 1,000 TPS run queued at that limit. With the
  scalar at 100 the builder reported no capacity shortfall, and achieved throughput equalled the signing rate.
- **Signing, not verification, is the limit.** `mach205` signs at 45 transactions per second per core when
  idle; sharing 32 threads with the node it sustained 760–840 per second, 7.7 times the 99 leanSPHINCS
  transactions per second measured earlier on the same harness. Node-side verification at 105 µs (`slh-dsa`) is about 80 ms of CPU per second at
  770 TPS, spread across sender-recovery threads.
- **Higher rates need signing elsewhere.** The gas limit allows about 1,100 such transfers per block and the
  scalar-100 footprint about 590 (about 2,900 TPS). Reaching that needs presigning before the run or a second
  signing machine (the M4 Max GPU signs a 16-batch at 0.82 ms per signature, about 1,200 per second).
- Some runs logged rejected submissions ("insufficient funds", 584 to 1,972 per run, resubmitted later) because
  each sender was funded with 0.05 ETH; every offered transfer that was not left in the buffer at the end was
  confirmed.

### Data-availability footprint per transaction

Read from receipts.

| Transfer | Raw bytes | Footprint gas | Gas billed (the declared limit) | Transactions per block at a 400M limit | Against secp256k1 |
|---|---|---|---|---|---|
| named secp256k1 | 166 | 40,000 (the 100-byte minimum) | 40,000 | 10,000 | 1× |
| Falcon-512, registered key | 770 | 243,600 | n/a | 1,644 | 6.1× fewer |
| Falcon-512, full form | 1,667 | 552,800 | 70,000 | 723 | 13.8× fewer |
| leanSPHINCS | 7,876 | 2,695,600 | 200,000 | 148 | 67× fewer |

These ratios do not depend on the gas limit.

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

Measured on the devnet during the load runs, from the growth of the builder's static files (the follower's
agree within 0.1%). The database itself grew by less than 1 MB per run: nearly all growth is transaction
data in static files, which are not compressed. Raw bytes per day are computed from transaction sizes.

| Transfer | Raw bytes | Raw bytes per day at 100 TPS (computed) | Transaction file bytes per transaction | All static files, bytes per transaction | Static files per day at 100 TPS (measured) |
|---|---|---|---|---|---|
| EIP-1559 | 112 | 1.0 GB | n/a | n/a | n/a |
| named secp256k1 | 166 | 1.4 GB | 243 | 317 | 2.7 GB |
| Falcon-512, registered key | 770 | 6.7 GB | about 850 | about 940 | 8.1 GB |
| Falcon-512, full form | 1,667 | 14.4 GB | 1,756 | 1,820 to 1,850 | 15.9 GB |
| leanSPHINCS | 7,876 | 68.0 GB | about 8,030 | about 8,210 | 71 GB |
| leanSPHINCS, signatures pruned, one proof per 1,000 | 419 | about 3.6 GB | n/a | n/a | n/a |

Each measured figure is the file growth over a run divided by the transfers confirmed in it (four
full-form Falcon-512 runs, five registered-key runs, one each of the others). The registered-key and
leanSPHINCS rows subtract an estimate for the setup transactions in the same blocks (funding, and 400
registrations per registered-key run), so they are approximate.

### Follower catching up after a restart

The follower was stopped, 2,000 TPS of Falcon-512 transfers ran for 30 seconds without it, and it was
started again 246 blocks behind (about 60,000 Falcon-512 transactions, 100 MB). From container start it took
2.85 s to be importing new blocks at the head: 0.1 s for headers, 1.0 s for bodies, 1.25 s to execute, then
live blocks. Load average was high (116) because the load generator had just finished.
