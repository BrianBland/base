# Post-quantum Base prototype: findings and recommendations

This is the summary of the post-quantum Base prototype. The design is in [SPEC.md](SPEC.md), the numbers in
[MEASUREMENTS.md](MEASUREMENTS.md), and the task history, including every review finding, in
[TASKS.md](TASKS.md). Nothing here has been audited. Section 6 lists what is unfinished or unverified.

## 1. What exists

| Area | State | Evidence |
|---|---|---|
| Falcon-512, leanSPHINCS, SLH-DSA-SHA2-128s and P-521 (classical) as Base transaction (type `0x79`) signature schemes, for named senders and named payers | Works on a devnet | [End-to-end runner, 69 of 69 steps including the key registry](reports/devnet-e2e-all-schemes.md); in-memory sequencer, batcher, L1 and verifier tests for the first two |
| Falcon-512 public key registry: register a key once, then send the signature alone | Works on a devnet, from the runner, the load test and the playground | Runner steps, load runs to 10,000 TPS offered, browser drive; independent review, findings fixed |
| SHRINCS | **Not implemented** | No Rust implementation matched the specification's test vectors |
| Verify precompiles at `0x…0201`, `0x…0202`, `0x…0203` and `0x…0205` | Works on a devnet | Same runs; independent reviews, findings fixed |
| Sequencer signing unsafe blocks with a PQ key (`v5` direct or certified ephemeral `EpochXmss` tag `0x10`) | Works on a devnet across Falcon-512, leanSPHINCS and SLH-DSA-SHA2-128s roots | [Phase 4 devnet run, 69/69 steps](reports/devnet-e2e-phase4.md); 46.4 µs block signing under `leanSPHINCS` `EpochXmss`; independent review + re-review `PASS` |
| Post-quantum consensus P2P (`/base/pq-transport/1`: pluggable PQ peer identity, hybrid `X25519 + ML-KEM-768`, 33-byte `"pq"` ENR locator) | Works on a devnet (`L2_PQ_P2P_REQUIRED=1`) | Builder and follower authenticate `leanSPHINCS` epoch-delegated identities and stay synced at 200 ms blocks; two review rounds, P1s fixed |
| Optional `secp256k1` and `ECRECOVER` tripwire (`PqSecp256k1Tripwire`: scheduled timestamp or one-way `ActivationRegistry` latch) | Works on a devnet (`base-pq tripwire`, 9/9 checks) | Rejects classical txs, `secp256k1` Base auth and `ECRECOVER` (`0x` return, `.stateful()` against cross-block cache splits) from block `N+1` while keeping `0x…aa04` seed recovery and PQ txs live |
| Privileged L2 addresses held by PQ keys | Works on a devnet as an opt-in mode | Former secp256k1 owner rejected, leanSPHINCS owner accepted |
| M-of-N accounts over any mix of schemes, with weights and owner rotation (configuration hash onchain); 2-of-2 also as a Solidity contract | Work on a devnet | Same runs, and the playground in a browser. **Pool-level review findings open (section 6)** |
| Aggregating `leanSPHINCS` and `leanXMSS` signatures into a STARK, including `16→1` recursive folding | Measured on the 32-core devbox (`leanXMSS` 7,536 sigs/s; `16→1` over 65,536 `leanXMSS` in 0.82 s), and `leanSPHINCS` run as a service against devnet blocks. **Not part of consensus** | [MEASUREMENTS.md section 7](MEASUREMENTS.md#7-signature-aggregation-leansphincs-leanxmss-and-k-ary-recursion); `base-pq-aggregator` |
| Recovering a secp256k1 account with a proof of seed ownership | Works on a devnet, driven from the playground. **Pool and payer-RPC review findings open (section 6)** | [Devnet run](reports/devnet-recovery.md): proof in 87 s, old key rejected afterwards |
| Playground website | Works in headless Chrome against the devnet: every scheme, M-of-N with rotation, and generating and submitting a recovery proof | Driven through every tab; the owner also used it by hand and found two defects, both fixed |
| Load-test workloads, CLI, devnet modes | Work | Used for everything above |

## 2. Recommendations

### Sequencer p2p signing key: Falcon-512 or certified `EpochXmss` (`0x10`) under a hash-based root

| | Falcon-512 (`v5` direct) | leanSPHINCS (`v5` direct) | `EpochXmss` (`0x10`, leanSPHINCS or SLH-DSA root) |
|---|---|---|---|
| Signing one block (devbox) | 131.5 µs | 123.8 ms (62% of a 200 ms slot) | **46.4 to 46.6 µs** (89 ms background tree rebuild every ~100 s) |
| Verifying one block (devbox) | 7.5 µs | 128.8 µs | **55.4 µs** cached (171–231 µs once per 1,024-block epoch) |
| Extra bytes per gossiped block | ~1.5 KB | ~7.7 KB | ~10.3 to 10.4 KB (~4.1 KB with Falcon root) |
| Assumptions & crash safety | NTRU lattice + float FFT | Hash-only, stateless | **Hash-only (SHA-256 + root)**; ephemeral RAM seed never persists, so restarts cannot reuse leaves |

Direct `Falcon-512` is smallest on the wire, while certified ephemeral `EpochXmss` (`--p2p.sequencer.pq-epoch`) delivers **hash-only block signing nearly 3× faster than Falcon-512** with zero persistent leaf-counter state: each 1,024-leaf SHA-256 WOTS+ Merkle tree is built from OS randomness in RAM, pre-rotated at leaf 512 on a background worker, and certified once off the critical path by the cold `leanSPHINCS` or `SLH-DSA-SHA2-128s` root key. Direct per-block `leanSPHINCS` has no slack at 200 ms blocks and is superseded by `EpochXmss`.

### User accounts: offer both, default to Falcon-512

Falcon-512 costs 18 times the L1 data of a secp256k1 transfer and about twice the gas; leanSPHINCS costs 89
times the data and about six times the gas, and takes 127 ms to sign. leanSPHINCS is the conservative choice
for keys that sign rarely, and is the only one of the two that can be aggregated today.

### Privileged addresses: leanSPHINCS, then 2-of-2

Owners and admins sign rarely, so size and signing time do not matter and hash-only security is worth
having. Move them to 2-of-2 configurable accounts once that code has cleared review.

### 2-of-2 accounts: native, not a contract

The native account cost 60,128 gas for a Falcon-512 2-of-2 transfer against 116,271 for the Solidity contract, and 173,472 against 409,760 for leanSPHINCS (at the adopted 17,000 verification gas). Keep the contract as the reference for what the precompiles cost to use from Solidity.

### Gas

| Operation | Adopted gas | Basis |
|---|---|---|
| Falcon-512 verification (precompile and transaction auth) | 3,000 | `ECRECOVER` parity; by time 985 (devbox) to 3,220 (Mac) |
| leanSPHINCS verification | 17,000 | by time against `ECRECOVER` |
| SLH-DSA-SHA2-128s verification | 175,000 | worst case, computed as 1.78 times a measured average |
| P-521 verification (classical) | 40,000 | by time against `ECRECOVER`, with the `aws-lc-rs` verifier |
| Each byte of a PQ auth blob | 16 | EIP-2028 non-zero calldata byte |
| Loading a registered Falcon-512 key | 2,700 | one cold account access plus copying the 899-byte entry |
| Registering a Falcon-512 key | 204,800 | a new account plus the code-deposit price for 899 bytes |
| First use of a configurable account (new storage slot) | 20,000 | `SSTORE` of a zero slot |
| Recovery proof verification | 1,800,000 (provisional) | about 13 ms priced like `ECRECOVER` |

Verification is priced by time against `ECRECOVER`. Data is the larger cost for both schemes: the per-byte
charge is 83% of Falcon-512's authentication gas and 87% of leanSPHINCS's.

### Aggregation: off the block path, streaming $k$-ary recursion, and `leanXMSS` for session keys

- Keep signatures in unsafe blocks. Followers verify them natively in 7.5 to 131 µs each, and nothing waits for a prover. Use a proof only where bytes are expensive: the L1 batch and stored history.
- **Chunked `16→1` recursion removes the RAM ceiling.** Monolithic `leanSPHINCS` hit 46.4 GiB at 4,096 signatures; proving 1,024-signature leaves (7.53 GiB) continuously as L2 blocks arrive and folding 16 leaves in `0.482 s` (4.16 GiB, 2.0% extra CPU) produces one 277.7 KiB proof for 16,384 signatures with **~2.0 s** end-of-batch lag (`~2.4 s` at depth 2 for 262,144 signatures).
- **`leanXMSS` aggregates 7.6× faster at 6.2× lower RAM than `leanSPHINCS`:** ~523 VM cycles/sig vs. ~5,481, reaching **7,290 sigs/s** on 16 threads (**7,536/s** on 32 threads, 7.47 GiB at 4,096 sigs) and folding **65,536 signatures (`16 × 4,096`) in 0.823 s** into one 298.8 KiB proof (`5,473 sigs/s` end-to-end). Pair stateless `leanSPHINCS` for cold/retail keys with `leanXMSS` session keys inside `0x…aa03` configurable accounts when L1 STARK aggregation is enabled.
- Switching aggregation on requires moving signatures out of the transaction hash ([SPEC section 8.1](SPEC.md#81-segregated-signatures-and-aggregate-proofs), not implemented here). Falcon-512 is not aggregated in `leanVM`; registering its public key once cuts L1 data by more than half with no prover (next section).

### Falcon public keys: register once (built)

A Falcon-512 transaction carries its 897-byte public key every time. An account can now register its key
once and send the signature alone afterwards ([SPEC section 3](SPEC.md#registered-public-keys)).

| Falcon-512 transfer | Full form | Key registered |
|---|---|---|
| Raw transaction | 1,663 bytes | 766 bytes |
| L1 data per transaction, 100 per batch (measured in the in-memory batcher and L1 harness) | 1,600 bytes | 704 bytes |
| Against an EIP-1559 transfer on L1 | 18 times | 7.9 times |
| Authentication gas | 30,428 | 18,776 |
| Transfers per 400M-gas block before the data-availability footprint limit (devnet) | 723 | 1,644 |
| Sustained on the devnet at 200 ms blocks | about 3,600 per second | about 8,200 per second |
| Transaction data on disk per transfer (devnet) | about 1,756 bytes | about 850 bytes |

- **No system contract with access control is needed.** A PQ address is the hash of the key, so a stored
  `address -> key` entry checks itself: anyone may register any key and nobody can register a wrong one.
- **It must be protocol state.** The pool and block validation read the key before execution, so it lives
  at a protocol-defined place: a precompile at `0x8130...aa05`, like the configurable-account one. A
  deployed Solidity contract would not do.
- **Registration is explicit**, one call costing 204,800 gas, and not implicit on first use: the first
  transaction's price would otherwise depend on state. It pays for itself in execution gas after 18
  transactions; the data saving starts with the first.
- **The key is stored as code**, not storage slots: one account read and one code read per transaction
  instead of 29 slot reads. The cost is 899 bytes of permanent state per account, in exchange for
  transaction data that expires.
- **The two forms sign different digests.** Otherwise anyone could put a registered (public) key back into
  someone else's transaction and raise what they pay. An independent review found this; it is fixed.
- Only Falcon-512 is registered: the other schemes' keys are 32 to 67 bytes. Owners of a configurable
  account still send their keys each time.

### Recovery prover: RISC Zero for the prototype, a purpose-built circuit for production

The proof must hide the seed. Of the provers surveyed, RISC Zero's STARK receipt is the only zkVM where
hiding is both implemented and documented, but the property is unproven and its own advisory saying so is
open. OpenVM 2, SP1, ZisK, Airbender, Pico and Stwo document no hiding before an elliptic-curve wrap.
The statement is small and fixed, which suits a hand-written circuit on a hiding hash-based scheme; the
estimate for that is 2 to 4 engineer-months plus audit. The node's verifier is keyed by proof system and
program, so the prover can be replaced.

**Proving in a browser** ([spike](reports/wasm-prover-feasibility.md)). RISC Zero's prover does not build
for WebAssembly and needs 4 to 5 GiB per segment against a 4 GiB limit. Plonky3 with its hiding commitment
scheme does run in single-threaded WebAssembly, unpatched: stand-in circuits (not the seed statement) proved
in 3.7 to 8.1 s using 0.46 to 1.19 GiB under Node. The estimate for an optimised seed-ownership circuit is
4 to 20 s and 0.5 to 3 GiB on a desktop; a straightforward circuit would not fit. It was not run in a
browser or with threads, and the circuit does not exist.

**Proof size.** 223 KB is already the output of RISC Zero's recursion; wrapping it again in the same kind
of proof does not shrink it, because size comes from queries and Merkle paths, not from the statement. A
sweep of Plonky3's parameters at 100 bits (its proven model) on a narrow stand-in circuit reached 253 KB
at best (4.7 s to prove) and 281 KB at 0.36 s, so a purpose-built hash-based proof would not be smaller
without a recursion step; with one, 100 to 200 KB is a design target, not a measurement. A pairing-based
wrap is a few hundred bytes but is not post-quantum, which defeats a recovery proof. Folding many users'
recoveries into one proof cuts bytes per user by an order of magnitude; it does not shrink a single proof.

The witness must be the wallet seed, not a derived key: wallets export account-level extended public keys,
and a quantum attacker turns those into valid witnesses for any statement that starts lower.

### Consensus P2P: `/base/pq-transport/1` now; migrate to Commonware (`GossipTransport` dual-stack) for production

- **Encryption answer:** symmetric `ChaCha20-Poly1305` (256-bit key, ~128-bit Grover security) does **not** need replacing, whereas `Noise_XX_25519` ECDH **must** add a PQ KEM (`ML-KEM-768`, 11 µs per operation) against harvest-now-decrypt-later recording of peer handshakes and future private streams. `/base/pq-transport/1` layers `ML-KEM-768` + directional `ChaCha20-Poly1305` + `PqPeerIdentity` (direct Falcon-512 or `EpochXmss`-delegated `leanSPHINCS`/`SLH-DSA`) inside Noise, advertising a 33-byte `"pq"` commitment in the 300-byte `discv5` ENR (194 B IPv4 / 209 B IPv6) — matching the architecture of Ethereum's `PQ-Eth` networking roadmap (Dec 2026 – May 2027).
- **Takeaways from Ethereum `pq-devnet-2` & `PQAI #2` (Dec 8, 2026):** `pq-devnet-2` keeps `libp2p`/`discv5` classical while standardizing **`ERC-8517`** mnemonic derivation (`m/5326/3600/<chain_id>/<role>/<i>`, `role = 1` for builders) and **`ERC-8519`** v5 PQ keystores, testing `EIP-8529` (`WOOF over waggle`) for ~280 KiB proof gossip, and freezing `leanSPHINCS`/`leanXMSS` parameters ahead of `Hegotá` (Q1 2027). Base should adopt `ERC-8517` (`role = 1`) + `ERC-8519` for sequencer/builder keys in place of raw hex seeds.
- **Why move Base consensus P2P to Commonware:** because `base/base` is the single canonical Base implementation, OP-Stack `libp2p` wire compatibility is only a temporary migration constraint. Replacing `base-consensus-{gossip,disc,peers,peer-types}` (~12,500 LoC across `libp2p` + `discv5`) behind the existing 3-method `GossipTransport` trait (`DualGossipTransport<Libp2p, Commonware>` during cutover, then deleting legacy P2P) removes **~10,000+ net lines of code**, eliminates 8× `gossipsub` mesh amplification and `Yamux` window stalls on multi-MB 200 ms PQ blocks, and drops the 300-byte UDP ENR ceiling. Because `commonware_p2p::authenticated` is a full mesh over known peer keys, run a two-tier layout: `authenticated` PQ full mesh across core sequencers/validators/edge relays, with bounded edge streaming to permissionless RPC followers.

### Signature scheme selection across workloads

| Workload | Recommended schemes | Why |
|---|---|---|
| **Sequencers, market makers, MEV searchers, P2P** (controlled infra, `<200 µs` sign) | **Registered `Falcon-512`** (`666 B`, `7.5 µs` verify), **`EpochXmss` / `LMS` session trees** (`46 µs` sign, hash-only), **`ML-DSA-44` (`aws-lc-rs`) reg** (`2,420 B`, `58 µs` sign, `21.2 µs` verify = **3,000 gas**, FIPS-204 HSMs), **`leanXMSS` session keys** (when L1-aggregated); watch **`MAYO-2` reg** (`186 B` sig) | Controlled actors can register keys once or rotate ephemeral session trees under a `0x…aa03` account. With `aws-lc-rs`, `ML-DSA-44` hits `ECRECOVER` verify parity (`3,000` gas; `ML-DSA-65` Level 3 = `5,000` gas) and is a strong stateless alternative for P2P (`PQ-Eth`) and FIPS-regulated actors despite 3.6× larger signatures than Falcon |
| **Cold custody, governance, `ProxyAdmin`, infrequent backups** (stateless mandatory) | **`SLH-DSA-SHA2-128s`** (`32 B` pk, `7,856 B` sig, `111 ms` sign with `slh-dsa` 0.2 or `22 ms` / `0.91 ms` (28 threads) / `0.83 ms` (Apple GPU) with experimental `mach205`, `175k` gas), **`leanSPHINCS`** (`32 B` pk, STARK-aggregatable); avoid `SLH-DSA-128f` onchain (`9.2 ms` sign costs `17,088 B` sig and `~490k` verify gas) and `SHAKE` (`6–7×` slower than `SHA2` on SHA-NI); watch **`SHRINCS`** (`~3.6 KB`) and **`SQIsign-I`** (`242 B` `pk+sig`) | Seed-phrase restore across air-gapped devices forbids stateful counters; `128s` strictly beats `128f` on verification gas and calldata whenever sub-200 ms cold signing is tolerable |

## 3. Scaling against classical cryptography

**200 ms blocks remain viable for the sequencer.** With a Falcon-512 sequencer the devnet held 200 ms
blocks at 2,000 Falcon-512 transfers per second with every transaction confirmed; building a block took
15 ms. At equal rates Falcon-512 blocks built faster than secp256k1 blocks. Offered 4,000 and 6,000 per
second, it settled at 3,615 per second with the cadence intact and block building at 20 ms: the limit
reached was the block's data-availability footprint (below), not CPU. With keys registered, the same
devnet sustained about 8,200 Falcon-512 transfers per second before the same limit, with block building
at 47 ms.

| Resource | Against secp256k1 | Observation |
|---|---|---|
| Signature verification CPU | Falcon-512 lower, leanSPHINCS about 6 times higher | 7.6 µs, 131 µs, against 23 µs |
| Block building | no worse | 8.5 ms (Falcon-512) against 11.5 ms (secp256k1) at 1,000 TPS |
| Block and gossip size | 10 to 70 times larger | 458 KB mean, 801 KB max per 200 ms block at 2,000 Falcon-512 TPS |
| L1 data | 18 times (Falcon-512), 89 times (leanSPHINCS) | the first limit reached |
| History storage | 15.9 GB per day (Falcon-512), 8.1 GB with registered keys, or 71 GB (leanSPHINCS) per 100 TPS, measured on disk | against 2.7 GB for named secp256k1 Base transactions |
| Follower catching up | no problem seen | 246 blocks of 2,000 Falcon-512 TPS (100 MB) caught up in 2.85 s after a restart |
| Client signing | leanSPHINCS 127 ms | the load generator, not the chain, capped leanSPHINCS at about 95 TPS |
| SLH-DSA-SHA2-128s transfers | 769 TPS, chain not saturated | signed with `mach205` (22 ms per signature); the load generator's signing on the same machine was the limit |

**New bottlenecks, in the order they bite:**

1. **L1 data.** At 14 blobs per L1 block, data alone caps Falcon-512 at about 95 transactions per second
   and leanSPHINCS at about 19, against about 1,700 for secp256k1.
2. **The batcher's data throttle.** It caps the size of a transaction the builder may include as its
   backlog grows, down to a floor below the size of any PQ transaction. In the test, PQ transactions stopped
   being included within seconds while secp256k1 transactions still flowed.
3. **The data-availability footprint limit.** A block's estimated compressed transaction data, times a
   scalar (400), may not exceed its gas limit. A Falcon-512 transfer counts 552,800 gas of footprint for
   about 52,000 gas of execution, and a leanSPHINCS transfer 2,695,600, against 40,000 for a secp256k1 transfer.
   So a block holds 13.8 times fewer Falcon-512 transfers, and 67 times fewer leanSPHINCS transfers, than
   secp256k1 transfers before this limit, at any gas limit: 723 Falcon-512 transfers per block at the
   devnet's 400,000,000. With a registered key, 1,644 fit. The scalar is set for secp256k1-sized
   transactions and would need revisiting.
4. **Proving throughput**, if aggregation is used: about 600 to 970 leanSPHINCS signatures per second per
   16-core machine. How it scales across machines was not measured.
5. **leanSPHINCS block signing**, if that key were chosen for the sequencer.

**What should be asynchronous.** Block production does not need to change. Aggregation proving has to sit
beside the batcher, off the block path, with raw signatures as the fallback so liveness never depends on a
prover. Sequencer signing runs on the network event loop today and should not.

## 4. Impact on L1

Data, before and after aggregation, per transaction posted:

| | Bytes | Per blob |
|---|---|---|
| secp256k1 (EIP-1559) | 89 | 1,467 |
| Falcon-512 | 1,600 | 81 |
| leanSPHINCS | 7,876 | 16.5 |
| leanSPHINCS, signatures replaced by one proof per 1,000 (computed) | 419 | 310 |
| Falcon-512, key registered once (measured in the harness) | 704 | 185 |

Timing:

- PQ data does not compress, so batches fill by raw size. The devnet's batcher fell behind immediately
  under PQ load: it posts one blob per L1 block, and 2,000 Falcon-512 transfers per second produce about
  295 blobs' worth every 12 seconds (1,000 per second: about 148).
- With aggregation the batch for a span cannot be posted until its proof exists. Proving 512 signatures took
  0.67 s and 4,096 took 4.9 s, small against a 12-second L1 slot. If the prover falls behind, the batcher
  must post raw signatures instead.
- Derivation would verify one proof per batch in about 8 to 9 ms instead of each signature.

Not examined, as out of scope: KZG, bridge and security council operations, and the elliptic-curve parts of
the ZK and TEE proofs.

## 5. Other areas that need to change

Found while building and running this, beyond the features themselves.

**Data path**

- **Batcher data throttle.** Its per-transaction limit must never fall below the largest valid PQ
  transaction, or throttling should account for PQ data separately. As configured it starves PQ
  transactions under backlog, and whenever it is active it excludes anything over 20,000 bytes, which
  includes a recovery transaction (about 225 KB). By its documented defaults it also caps a block at
  130,000 bytes of data even when idle, which is about 81 Falcon-512 or 16 leanSPHINCS transfers per 200 ms
  block; that cap was raised for the unthrottled load tests and was not observed separately.
- **Data-availability footprint scalar.** With the default of 400, PQ transactions fill a block's
  footprint allowance long before its gas (section 3). Either the scalar or the way PQ auth bytes count
  towards it needs a decision; aggregation or registered keys reduce the bytes themselves.
- **Transaction pool size limit.** The default maximum transaction size is below a recovery transaction.
  Being addressed with the recovery work.
- **No pruning of signatures.** History grows by the full signature size.

**Sequencer and p2p**

- **Activation gap.** A PQ sequencer cannot publish before PQ block signing activates, so followers advance
  only through L1 until then (about a minute on the devnet). A real rollout needs the secp256k1 key to keep
  signing until activation.
- **Signing on the event loop.** Block signing is synchronous on the network actor.
- **Remote signer and high availability.** The remote signer is secp256k1 only, and only the
  single-sequencer devnet was run; the conductor path is untested with a PQ key.
- **Peer scoring is off by default**, so a peer replaying the sequencer's public key with a bad signature
  costs a verification and pays no penalty.
- **Discovery UDP and execution P2P.** Consensus TCP connections now support `/base/pq-transport/1` (`X25519 + ML-KEM-768` + PQ peer identity), while `discv5` UDP packet signatures (`enr` v4) and execution-layer `RLPx` (`devp2p`) remain `secp256k1`.

**Accounts and transactions**

- **Optional `secp256k1` tripwire leaves L1 deposits and validity predicates untouched.** Once `PqSecp256k1Tripwire` is triggered (by `pq_secp256k1_tripwire_time` or the irreversible `ActivationRegistry` latch), classical transactions, `secp256k1` Base auth, `ECRECOVER`, and native B20 `permit` are disabled from the next block while `0x…aa04` seed-ownership recovery remains open. Unrecovered L1 `0x7e` deposits (indistinguishable on L2 from aliased L1 contracts) and the `secp256k1`-only validity-predicate sidecar remain outside this L2 switch.
- **Gas-limit billing** charges the declared limit, and PQ authentication gas is large, so wallets must
  estimate tightly or overpay several times over.
- **Wallet support.** No hardware wallet path; Falcon-512 signing needs side-channel care; deriving PQ keys
  from a seed is not standardized (this prototype uses its own derivation).

**Proofs and deployment**

- **Proof programs.** The PQ libraries are now dependencies of code the ZK and TEE proof clients compile;
  they were not built for those targets. Blocks containing recovery transactions cannot be proven. The
  proof program takes the devnet's activation admin from a built-in constant.
- **Second EVM implementation (`evm2`)** has the stateless verify precompiles but not Base transaction
  execution or the configurable-account precompile.
- **Deployer.** It assigns every privileged L2 role to one owner that also holds L1 roles, so PQ owners
  cannot be set at genesis; the devnet mode hands them over right after start.
- **leanVM** needs a newer Rust than this repository pins, serializes proofs within a process, and its
  proofs are not zero knowledge.
- **RISC Zero**: unproven zero knowledge, its proving network is retired, and the program identifiers used
  here come from a non-reproducible build.

## 6. Unfinished and unverified

- **Configurable accounts and account recovery went through four review rounds.** No round after the
  first found a consensus problem. The serious first-round findings are fixed and were confirmed fixed by
  later reviewers: a signature could be stripped from a weighted account (a flaw in the specification's
  rule); a recovery proof did not bind the transaction it authorized; a malformed proof or a malformed
  precompile call could crash the node; the retired key kept authority through deposits and delegations;
  and block validity depended on a build flag. Every later round found new denial-of-service and liveness
  problems in the transaction pool and the payer RPC, mostly in code the previous round had added, so the
  review loop was stopped. Open after the last round:
  - **Payer RPC, work before rejection.** The larger request ceiling that lets a recovery through applies
    to every `payer_sendTransaction`; an oversized non-recovery request is decoded before it is rejected,
    and a recovery for the wrong chain is decoded twice.
  - **Payer RPC, checks before proof verification.** A nonce-free recovery carrying a delegation reaches
    proof verification although inclusion always rejects it; the validity window is checked against the
    head's whole second, so an honest recovery with a sub-second window can be refused and an expired one
    verified.
  - **Pool, lockout of new configurable-account senders.** A transaction rejected late in validation
    (delegated validity, data-availability footprint) keeps its watcher registration; and when the registry
    is one slot short of full, a transaction needing two slots is told to retry after a reset that never
    comes.
  - **Startup check.** The test covers the chain parser with an injected policy; a build that really lacks
    the verifier is not tested.
- **Nothing rate-limits unauthenticated proof verification.** A funded account can be named in recoveries
  with bad proofs, and each costs the pool about 15 ms.
- **SLH-DSA-SHA2-128s and P-521 had one review.** It found that P-521 accepted a key encoding the
  specification forbids (fixed). SLH-DSA's price covers a computed worst case, not a measured one. The
  later switch of P-521 verification to `aws-lc-rs` was not reviewed independently; it is tested against
  the previous verifier on Wycheproof vectors and mutated signatures. SHRINCS
  is not implemented: no Rust implementation matched its specification's test vectors.
- **The key registry had one review.** Its findings are fixed except one: when a node's database cannot
  supply an entry's code, transaction validation reports an invalid transaction where it should stop with
  a database error.
- **P-521 verifies with different libraries in node and browser builds.** A review found they agree,
  except that they decode a compressed key whose `y` coordinate is tiny to opposite points (a parity bug
  in the RustCrypto crate, derived by the reviewer and not run). An honest key hits this with probability
  about 2^-460. A proof program built with `std` would select `aws-lc-rs`, which may not build for a zkVM.
- **The M-of-N demo tooling was not reviewed.**
- **Phase 4 reviews (`EpochXmss`, `/base/pq-transport/1`, `secp256k1` tripwire).** Cross-family review and re-review passed `EpochXmss` (`03762a02a7`, `OK with notes`) and verified all consensus/precompile-cache/EVM-builder fixes on the tripwire (`6f890f88fc`, `77e43a9f1c`), including marking `0x01` `.stateful()` from Zenith so Reth's cross-block `PrecompileCache` cannot serve a pre-tripwire `ecrecover` hit, and allowing unsigned `eth_call` (`disable_fee_charge`) simulations after activation. Remaining open notes: `BaseZkvmPrecompiles` in out-of-scope ZK proof crates does not wire the tripwire switch; a txpool admission validated right as the head flips can linger until block building rejects it, and a transient head-latch DB read failure evicts pooled classical transactions; and restarting an ephemeral-key P2P node twice within the same Unix second reuses the wall-clock ENR `seq`.
- **The recovery prover's zero-knowledge claim** rests on the builder's reading of RISC Zero's source and
  documentation; it was not checked independently, and RISC Zero itself calls the property unproven. The
  program identifier pinned in the node comes from a non-reproducible macOS build.
- **Signature aggregation is not in consensus.** Leaf and `16→1` recursive merging for both `leanXMSS` and `leanSPHINCS` were re-measured on the quiet devbox (load average 3.1 to 8.5, [MEASUREMENTS.md section 7](MEASUREMENTS.md#7-signature-aggregation-leansphincs-leanxmss-and-k-ary-recursion)).
- **Load tests ran with the load generator, another benchmark and a mainnet node on the same machine.**
  Latencies are indicative. The devnet's L1 posts one blob per block, far less than mainnet.
- **No cryptographic review** of `fn-dsa`, `lean_sphincs`, leanVM or RISC Zero was done; Falcon-512 signing
  here derives its randomness deterministically from the key and message.
- **Not run:** a multi-sequencer devnet, the local Podman devnet, and workspace-wide tests (only the
  suites that touch this work, plus a workspace-wide compile check on Linux).
