# Post-quantum Base prototype: measurements

Every number here was measured on this branch unless it is marked "computed". Sources are linked per section.
Recommendations that follow from them are in [REPORT.md](REPORT.md).

## Machines and caveats

| Name | Machine | Used for |
|---|---|---|
| devbox | AMD Ryzen AI Max+ 395, 16 cores / 32 threads, AVX-512, 125 GiB, Linux | benchmarks, the Docker devnet, load tests, aggregation |
| Mac | Apple M4 Max, 14 cores, 36 GB, macOS | builder-run benchmarks, the recovery prover, the browser |

- The devbox also runs a live Base mainnet node, and during the load tests another benchmark was running on
  it. Its 1-minute load average was 2 to 8 for the benchmarks and the aggregation sweep, and higher during
  the load tests. Treat load-test latencies as indicative.
- The Mac was heavily loaded throughout (load average 15 to 200). Mac timings are rough; sizes, gas and cycle
  counts do not depend on load.
- The load generator ran on the devbox itself, next to the devnet it was loading.

## 1. Signature operations

Criterion, release build, devbox, two runs (range shown). Source: `crates/common/pq/benches/pq_signatures.rs`.

| Operation | secp256k1 | Falcon-512 | leanSPHINCS |
|---|---|---|---|
| Verify (secp256k1: recover) | 22.3 to 23.1 µs | 7.5 to 7.7 µs | 130.5 to 134.9 µs |
| Sign | 15.0 to 15.3 µs | 129.7 to 135.1 µs | 126.6 to 126.8 ms |
| Key generation | n/a | 2.54 to 2.56 ms | 65.8 to 66.8 ms |
| Address from public key | n/a | 1.6 µs | 0.24 µs |
| Signature bytes | 65 | 666 | 7,740 |
| Public key bytes in the transaction | 0 (recovered) | 897 | 32 |

On the Mac under load the same benchmark gave verify 17.1 / 13.3 / 119.4 µs: Falcon-512 is about 3 times
cheaper than recovery on the x86 machine and only slightly cheaper on the ARM one.

In a browser (WebAssembly build of the same crates, headless Chrome on the Mac, one sample each):

| Operation | secp256k1 | Falcon-512 | leanSPHINCS |
|---|---|---|---|
| Key generation | 3.6 ms | 6.6 ms | 61 ms |
| Sign | 1.5 ms | 3.2 ms | 127 ms |
| Verify | 1.1 ms | 0.2 ms | 0.4 ms |

## 2. Verify precompiles and suggested gas

Criterion on the precompile entry point with valid inputs, same run as `ECRECOVER`. Source:
`crates/common/precompiles/benches/pq_verify.rs`.

| Precompile | devbox (two runs) | Mac (load about 30) | Gas during benchmark |
|---|---|---|---|
| `ECRECOVER` | 23.0 to 23.3 µs | 19.5 µs | 3,000 |
| `P256VERIFY` | 131.9 to 133.1 µs | 172.6 µs | 6,900 |
| Falcon-512 verify (`0x…0201`) | 7.59 to 7.63 µs | 20.9 µs | 3,000 (provisional) |
| leanSPHINCS verify (`0x…0202`) | 128.5 to 130.9 µs | 100.4 µs | 6,000 (provisional) |
| Keccak-256 of 1,595 bytes | 2.66 to 2.69 µs | 1.7 µs | n/a |
| Keccak-256 of 7,804 bytes | 12.7 to 12.9 µs | 10.2 µs | n/a |

Priced by time against `ECRECOVER` (3,000 gas):

| Operation | devbox | Mac | Suggested | Why |
|---|---|---|---|---|
| Falcon-512 verification | 985 gas | 3,220 gas | **3,000** | Parity with `ECRECOVER` covers the slower machine. About 1,000 would be justified on x86 alone |
| leanSPHINCS verification | 16,800 gas | 15,450 gas | **17,000** | The former provisional 6,000 underpriced it by almost 3 times |

`P256VERIFY` takes the same time as leanSPHINCS verification and is priced at 6,900, so by that precedent
leanSPHINCS would be about 6,800 and Falcon-512 about 400. The `ECRECOVER` anchor is the conservative one
and is the basis for the adopted 3,000 (Falcon-512) and 17,000 (leanSPHINCS) prices.

**SLH-DSA-SHA2-128s and P-521**, measured later at `58d4766f47` with the same benches (devbox load 4 to 8
with another benchmark running, two runs; Mac load about 20, one run):

| Operation | devbox | Mac | Gas by time, devbox | Gas by time, Mac | Adopted |
|---|---|---|---|---|---|
| `ECRECOVER` | 22.8 to 23.1 µs | 16.4 µs | 3,000 | 3,000 | |
| leanSPHINCS verify | 130.1 to 130.5 µs | 87.7 µs | 16,900 to 17,200 | 16,100 | 17,000 (unchanged) |
| SLH-DSA-SHA2-128s verify, one fixed signature | 198 to 200 µs | 524 µs | 26,200 | 96,100 | |
| SLH-DSA-SHA2-128s verify, worst case (computed) | | | 46,700 | 171,400 | **175,000** |
| P-521 verify, precompile, RustCrypto `p521` (replaced) | 1.217 to 1.220 ms | 0.641 ms | 159,800 | 117,500 | 161,000 until `14869184d6` |
| P-521 verify, called directly | 0.839 to 0.840 ms | 0.628 ms | 110,500 | 115,200 | |

- **SLH-DSA worst case.** Verification walks 35 hash chains at each of 7 layers, and how far it walks
  depends on the data: about 270 chain hashes per layer on average and at most 510. Counting the fixed
  hashes as well, that is about 2,143 hashes on average and 3,823 at most, a factor of 1.78. The worst case
  is that factor applied to the measured time. It is computed, not measured: reaching it needs hash outputs
  nobody can choose, but an invalid signature can be ground part of the way there, and the precompile does
  the work before it fails. The adopted price adds about 2% for not knowing where the one benchmarked
  signature sits around the average.
- **SLH-DSA is 2.6 times slower on the Mac than on the devbox**, the reverse of leanSPHINCS. Not
  investigated; the price follows the slower machine.
- **P-521 through the precompile was 45% slower than the direct call on the devbox** with the RustCrypto
  crate, and the same on the Mac. Not explained, and it no longer matters: see below.

**P-521 with a faster verifier.** The RustCrypto `p521` crate's field arithmetic is generic. Native builds
now verify with `aws-lc-rs` 1.17.3 (`14869184d6`); browser and `no_std` builds keep the RustCrypto crate.
The same accept and reject rules are enforced before either is called, and both are compared on Wycheproof
vectors and on generated signatures with mutations.

| P-521 verification, compressed key | devbox | Mac |
|---|---|---|
| RustCrypto `p521` 0.13.3, standalone | 828 µs | 676 µs |
| OpenSSL 3.6 / 4.0, standalone | 305 µs | 287 µs |
| `aws-lc-rs` 1.17.3, standalone | 251 µs | 218 µs |
| Through the precompile at `14869184d6` | 252 to 254 µs | 216 to 217 µs |
| `ECRECOVER` in the same runs | 23.3 to 23.9 µs | 16.3 to 16.4 µs |
| Gas by time | 31,600 to 32,700 | 39,500 to 39,900 |

Adopted: **40,000**, down from 161,000. Devbox load was 7 to 11 and Mac load about 20, two runs each.
- Whether leanSPHINCS verification time also depends on the data was not checked.

Transaction authentication (SPEC section 3) charges the same verification gas plus 2,100 and 16 gas per
byte of the auth blob. The per-byte charge dominates:

| Authentication | Blob bytes | Verification | Per-byte charge | Total with suggested values | Against secp256k1 (5,100) |
|---|---|---|---|---|---|
| Falcon-512 | 1,583 | 3,000 | 25,328 | 30,428 | 6.0× |
| leanSPHINCS | 7,792 | 17,000 | 124,672 | 143,772 | 28× |
| 2-of-2, secp256k1 + Falcon-512 | 1,763 | 6,000 | 28,208 | 38,408 | 7.5× |
| 2-of-2, secp256k1 + leanSPHINCS | 7,972 | 20,000 | 127,552 | 151,752 | 30× |
| SLH-DSA-SHA2-128s | 7,908 | 175,000 | 126,528 | 303,628 | 60× |
| P-521 (classical) | 219 | 40,000 | 3,504 | 45,604 | 8.9× |

The 2-of-2 totals include 4,200 rather than 2,100: one more cold storage read, of the stored configuration
hash.

Other operations, priced the same way:

| Operation | Measured | Suggested gas |
|---|---|---|
| Seed-ownership recovery proof verification | 13.2 ms (Mac, load about 150) | 1,800,000 provisional, plus 16 per byte of a 223 KB proof: about 5.4 million in total |
| Aggregate proof verification, if it were charged onchain | 7.4 to 9.0 ms for 1 to 4,096 signatures | about 1.0 to 1.2 million per proof; about 1,200 per signature at 1,000 per proof, against 17,000 native |
| Configurable account: read of the stored configuration hash | one cold storage read | 2,100 |
| Configurable account: first-use write of the hash | one new storage slot | 20,000 |

## 3. Transactions on the devnet

Receipts from `base-pq e2e` on the Docker devnet (release build, 200 ms blocks), with the provisional
constants. Sources: [secp256k1 sequencer run](reports/devnet-e2e-k1-sequencer.md),
[Falcon-512 sequencer run](reports/devnet-e2e-falcon-sequencer.md).

| Operation | Gas used | Transaction bytes | Auth bytes |
|---|---|---|---|
| EIP-1559 transfer | 25,200 | 112 | 65 |
| Base transaction, bare secp256k1 | 26,820 | 122 | 65 |
| Falcon-512 transfer | 52,148 | 1,662 | 1,583 |
| leanSPHINCS transfer | 154,492 | 7,872 | 7,792 |
| secp256k1 sender, Falcon-512 payer | 59,848 | 1,728 | 65 + 1,583 |
| secp256k1 sender, leanSPHINCS payer | 162,192 | 7,937 | 65 + 7,792 |
| Native 2-of-2 transfer, secp256k1 + Falcon-512 | 60,128 | 1,842 | 1,763 |
| Native 2-of-2 transfer, secp256k1 + leanSPHINCS | 162,472 | 8,052 | 7,972 |
| Native 2-of-2 `updateConfig`, Falcon-512 | 106,564 | 2,239 | 1,763 |
| Solidity 2-of-2 `execute`, Falcon-512 | 116,199 | 2,136 | n/a |
| Solidity 2-of-2 `execute`, leanSPHINCS | 410,122 | 8,312 | n/a |
| Solidity 2-of-2 deployment | 946,088 | 4,249 | n/a |
| leanSPHINCS system owner calling `FeeVault.setRecipient` | 348,084 | 7,911 | 7,792 |

The native 2-of-2 costs about half the gas of the contract for Falcon-512 and about 40% for leanSPHINCS.
`eth_estimateGas` for a bare call to the verify precompiles returned 84,033 (Falcon-512, 1,595 bytes of
calldata) and 335,157 (leanSPHINCS, 7,804 bytes): calldata, not verification, is the cost.

## 4. L1 data

Production batcher path in the in-memory harness: single batches, Brotli quality 9, 100 distinct transfers
per batch. Source: [reports/da-measurements.md](reports/da-measurements.md).

| Transaction | Raw bytes | Bytes posted to L1 | Against EIP-1559 | Per 130,020-byte blob |
|---|---|---|---|---|
| EIP-1559 transfer | 112 | 88.6 | 1× | 1,467 |
| Base transaction, bare secp256k1 | 123 | 87.7 | 1× | 1,482 |
| Base transaction, named secp256k1 | 163 | 109.1 | 1.2× | 1,192 |
| Falcon-512 sender | 1,663 | 1,600.3 | 18× | 81 |
| secp256k1 sender + Falcon-512 payer | 1,729 | 1,665.4 | 19× | 78 |
| leanSPHINCS sender | 7,872 | 7,875.9 | 89× | 16.5 |

PQ keys and signatures do not compress at all. Computed from those figures, not run, except the
registered-key row, which was measured the same way as the first three (100 transfers in one batch, at
`1853b2a25c`):

| What | Bytes per transaction | Per blob | Transactions per second at 6 / 14 / 21 blobs per 12 s |
|---|---|---|---|
| EIP-1559 | 88.6 | 1,467 | 734 / 1,712 / 2,568 |
| Falcon-512 | 1,600 | 81 | 41 / 95 / 142 |
| Falcon-512, key registered once (measured; 766 raw bytes) | 704 | 185 | 92 / 215 / 323 |
| leanSPHINCS | 7,876 | 16.5 | 8 / 19 / 29 |
| leanSPHINCS, one 290 KB proof per 1,000 signatures | 419 | 310 | 155 / 362 / 543 |
| leanSPHINCS, one 290 KB proof per 10,000 signatures | 158 | 823 | 411 / 960 / 1,440 |

## 5. Unsafe block signing

Envelope sizes are from the builder's unit measurements; timings from section 1; propagation from the devnet.

| Sequencer key | Extra bytes per gossiped block against today's envelope (after snappy) | Sign | Verify |
|---|---|---|---|
| secp256k1 on the new envelope | 1 (0) | 15 µs | 23 µs |
| Falcon-512 | 1,499 (1,567) | 0.13 ms | 7.6 µs |
| leanSPHINCS | 7,708 (8,243) | 127 ms | 131 µs |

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

## 6. Load on the devnet

Docker devnet on the devbox, release build, 200 ms blocks, 30-second runs, L2 gas limit raised so runs are
not gas-bound. Latency is submission to inclusion as seen by the load generator. Build timings are the
builder's own metrics.

### With the batcher's data throttle disabled

| Sequencer | Workload | Achieved | Confirmed | Latency p50 / p99 | Block build p50 | of which execution | Block bytes, mean / max |
|---|---|---|---|---|---|---|---|
| Falcon-512 | named secp256k1 | 1,000 TPS | 100% | 201 / 218 ms | 11.5 ms | 7.6 ms | 29 KB / 43 KB |
| Falcon-512 | named secp256k1 | 3,000 TPS | 100% | 148 / 212 ms | 25.3 ms | 19.6 ms | 73 KB / 128 KB |
| Falcon-512 | Falcon-512 | 1,000 TPS | 100% | 138 / 201 ms | 8.5 ms | 4.4 ms | 280 KB / 448 KB |
| Falcon-512 | Falcon-512 | 2,000 TPS | 100% | 210 / 227 ms | 14.8 ms | 8.2 ms | 458 KB / 801 KB |
| Falcon-512 | native 2-of-2, secp256k1 + Falcon-512 | 499 TPS | 100% | 199 / 250 ms | n/a | n/a | n/a |
| Falcon-512 | leanSPHINCS | 50 TPS | 100% | 114 / 218 ms | n/a | n/a | 58 KB / 119 KB |
| Falcon-512 | leanSPHINCS | 96 TPS | 100% | 181 / 305 ms | n/a | n/a | 104 KB / 805 KB |
| leanSPHINCS | named secp256k1 | 998 TPS | 100% | 150 / 211 ms | 11.2 ms | 7.5 ms | 29 KB / 43 KB |
| leanSPHINCS | Falcon-512 | 999 TPS | 100% | 126 / 201 ms | 8.5 ms | 4.4 ms | 279 KB / 510 KB |
| leanSPHINCS | Falcon-512 | 1,997 TPS | 100% | 200 / 237 ms | 16.0 ms | 9.5 ms | 457 KB / 781 KB |
| leanSPHINCS | leanSPHINCS | 50 TPS | 100% | 116 / 230 ms | n/a | n/a | 58 KB / 127 KB |

- Block-to-block time stayed at 200 ms at the median in every run. Its p99 was 204 to 217 ms, except
  273 ms during the 96 TPS leanSPHINCS run, when the load generator's signing was competing for CPU.
- At equal transaction rates, blocks of Falcon-512 transfers built faster than blocks of secp256k1
  transfers (8.5 ms against 11.5 ms at 1,000 TPS).
- The leanSPHINCS rows are limited by the load generator: signing takes 127 ms per transaction, and it
  reached 94 to 99 signatures per second. The 96 TPS row's latency reflects that signing competing with
  the node for CPU.
- L1 fell far behind in every run (for example 330 of 1,754 blocks safe), because this devnet posts one
  blob per L1 block.

### Where Falcon-512 throughput stops at 200 ms blocks

Same devnet at `c90fe07a83` (Falcon-512 sequencer, throttle disabled, L2 gas limit 400,000,000), 30-second
runs, load average 4 to 13 while they ran.

| Workload | Offered | Achieved | Confirmed | Latency p50 / p99 | Transactions per block, p50 | Block build p50 / p99 | Block-to-block p99 / max | Largest block |
|---|---|---|---|---|---|---|---|---|
| named secp256k1 | 3,000 TPS | 3,000 TPS | 100% | 201 / 242 ms | 599 | 27.9 / 35.8 ms | 210 / 233 ms | 122 KB |
| Falcon-512 | 2,000 TPS | 1,998 TPS | 100% | 203 / 231 ms | 399 | 15.2 / 23.2 ms | 208 / 229 ms | 978 KB |
| Falcon-512 | 4,000 TPS | 3,613 TPS | 100% | 422 ms / 5.8 s | 722 | 19.7 / 32.9 ms | 214 / 235 ms | 1,209 KB |
| Falcon-512 | 6,000 TPS | 3,615 TPS | 100% | 590 ms / 13.0 s | 722 | 20.4 / 34.8 ms | 214 / 247 ms | 1,209 KB |
| leanSPHINCS | 100 TPS | 99 TPS | 100% | 195 / 316 ms | n/a | n/a | 267 / 302 ms | 821 KB |

- **The ceiling is the data-availability footprint, not CPU.** Each block's footprint (the estimated
  compressed size of its transactions times a scalar, 400 here, the default) may not exceed the block gas
  limit. A full block had 723 Falcon-512 transfers and a footprint of 399,764,400 against the 400,000,000
  limit, while building took 20 ms of the 200 ms slot.
- Footprint per transaction, read from receipts:

| Transfer | Raw bytes | Footprint gas | Gas billed in these runs (the declared limit) | Transactions per block at a 400M limit |
|---|---|---|---|---|
| named secp256k1 | 166 | 40,000 (the 100-byte minimum) | 40,000 | 10,000 |
| Falcon-512 | 1,667 | 552,800 | 70,000 | 723 |
| leanSPHINCS | 7,876 | 2,695,600 | 200,000 | 148 |

  So at any gas limit, a block bound by its footprint holds 13.8 times fewer Falcon-512 transfers and 67
  times fewer leanSPHINCS transfers than secp256k1 transfers. With a registered key a Falcon-512 transfer's
  footprint is 243,600 and 1,644 fit per block (next section): 6.1 times fewer than secp256k1.
- Past the ceiling the excess queued and was all included later; nothing was dropped in these 30-second
  runs. The 200 ms cadence held throughout.
- The leanSPHINCS row's cadence p99 reflects the load generator's signing competing with the node for CPU.

### Falcon-512 with registered keys

Same devnet at `fd2643507e`, rebuilt, 30-second runs, load average 3 to 14 while they ran. In the
registered-key runs each sender registered its key during setup and then sent signature-only transfers.

| Workload | Offered | Achieved | Confirmed | Latency p50 / p99 | Transactions per block, p50 | Block build p50 / p99 | Block-to-block p99 / max | Block bytes, mean / max |
|---|---|---|---|---|---|---|---|---|
| Falcon-512, full form | 2,000 TPS | 1,997 TPS | 100% | 134 / 211 ms | 399 | 14.3 / 17.3 ms | 204 / 219 ms | 666 KB / 717 KB |
| Falcon-512, key registered | 2,000 TPS | 1,997 TPS | 100% | 130 / 201 ms | 400 | 14.8 / 17.1 ms | 205 / 302 ms | 294 KB / 387 KB |
| Falcon-512, key registered | 4,000 TPS | 3,995 TPS | 100% | 196 / 220 ms | 799 | 25.6 / 30.6 ms | 209 / 241 ms | 579 KB / 711 KB |
| Falcon-512, key registered | 6,000 TPS | 5,996 TPS | 100% | 210 / 231 ms | 1,199 | 37.1 / 44.6 ms | 207 / 253 ms | 857 KB / 1,243 KB |
| Falcon-512, key registered | 8,000 TPS | 7,947 TPS | 100% | 199 ms / 1.05 s | 1,470 | 47.0 / 67.2 ms | 224 / 303 ms | 1,115 KB / 1,271 KB |
| Falcon-512, key registered | 10,000 TPS | 8,176 TPS | 100% | 379 ms / 7.2 s | 1,640 | 44.5 / 64.2 ms | 227 / 247 ms | 1,186 KB / 1,271 KB |

- **The ceiling moved from 723 to 1,644 transfers per block** (about 3,600 to about 8,200 per second), and
  it is still the data-availability footprint: a full block carried a footprint of 399,841,600 against the
  400,000,000 limit. A registered-key transfer is 770 raw bytes with a footprint of 243,600, against 1,667
  bytes and 552,800 for the full form. The earlier estimate of 2,060 per block assumed the footprint would
  fall in proportion to the raw size; it fell less, because the bytes that remain are the incompressible
  signature.
- Block building reached 47 ms at the median (67 ms at p99) near the ceiling, so CPU is no longer far
  behind: about a quarter of the slot at 1,470 transfers per block.
- Blocks at the ceiling are about 1.2 MB every 200 ms, the same size as full-form blocks at their ceiling.
- Bytes per transaction in blocks fell from 1,668 to 777.
- Transaction data on disk: about 1,756 bytes per full-form transfer and about 850 per registered-key
  transfer (section 9).
- L1 fell far behind in every run, as before (693 of 3,725 blocks safe at the end).

### With the batcher's data throttle as configured

| Workload | Offered | Result | Latency p50 / p99 |
|---|---|---|---|
| named secp256k1 | 1,000 TPS | 100% confirmed | 129 / 202 ms |
| Falcon-512 | 1,000 TPS | 132 TPS, 70% confirmed | 4.8 s / 30 s |
| named secp256k1, immediately afterwards | 3,000 TPS | 113 TPS | 35 s / 82 s |
| leanSPHINCS, 2-of-2, Falcon-512 again | n/a | did not start: the calibration transaction was never included | n/a |

The batcher (`op-batcher`) limits the builder's block and transaction data size once the data it has not
yet posted exceeds 3.2 MB, reaching its tightest limits at 12.8 MB. Its log showed the per-transaction
limit falling from 19,999 bytes to about 1,110 and the per-block limit from 129,997 bytes to about 8,200
within seconds of the Falcon-512 run starting. No PQ transaction fits under 1,110 bytes.

## 7. Aggregation of leanSPHINCS signatures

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
- Recursive merging (measured at very high machine load, so indicative): merging 2 proofs of 128
  signatures took 132 ms and 16 took 723 ms; the merged proof is 262 to 310 KB and verifies in about 12 ms.
  One large proof was faster than proving leaves and merging them for the same signatures (about 28% faster
  at 4,096, by a model built from separately measured parts, not an end-to-end run).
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

Computed from transaction sizes in section 3, for transfers only:

| 100 transactions per second of | Transaction bytes per day |
|---|---|
| EIP-1559 | 1.0 GB |
| Falcon-512 | 14.4 GB |
| leanSPHINCS | 68.0 GB |
| leanSPHINCS with signatures pruned, one proof per 1,000 | about 3.6 GB |

Measured on the devnet during the runs above, from the growth of the builder's static files (the follower's
agree within 0.1%). The database itself grew by less than 1 MB per run: nearly all growth is transaction
data in static files, which are not compressed.

| Transfer | Raw bytes | Transaction file bytes per transaction | All static files, bytes per transaction | At 100 TPS, per day |
|---|---|---|---|---|
| named secp256k1 | 166 | 243 | 317 | 2.7 GB |
| Falcon-512 | 1,667 | 1,756 | 1,820 to 1,850 | 15.9 GB |
| Falcon-512, key registered | 770 | about 850 | about 940 | 8.1 GB |
| leanSPHINCS | 7,876 | about 8,030 | about 8,210 | 71 GB |

Each figure is the file growth over a run divided by the transfers confirmed in it (four Falcon-512 runs,
five registered-key runs, one each of the others). The secp256k1 row is a named Base transaction, not an
EIP-1559 one (112 bytes). The registered-key and leanSPHINCS rows subtract an estimate for the setup
transactions in the same blocks (funding, and 400 registrations per registered-key run), so they are
approximate. An earlier version of this table gave 1,726 and 1,800 bytes and 15.5 GB for Falcon-512: it
had divided by a count that included the small funding transactions.

### Follower catching up after a restart

The follower was stopped, 2,000 TPS of Falcon-512 transfers ran for 30 seconds without it, and it was
started again 246 blocks behind (about 60,000 Falcon-512 transactions, 100 MB). From container start it took
2.85 s to be importing new blocks at the head: 0.1 s for headers, 1.0 s for bodies, 1.25 s to execute, then
live blocks. Load average was high (116) because the load generator had just finished.
