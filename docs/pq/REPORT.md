# Post-quantum Base prototype: findings and recommendations

This is the summary of a one-day prototype. The design is in [SPEC.md](SPEC.md), the numbers in
[MEASUREMENTS.md](MEASUREMENTS.md), and the task history, including every review finding, in
[TASKS.md](TASKS.md). Nothing here has been audited. Section 6 lists what is unfinished or unverified.

## 1. What exists

| Area | State | Evidence |
|---|---|---|
| Falcon-512, leanSPHINCS, SLH-DSA-SHA2-128s and P-521 (classical) as Base transaction (type `0x79`) signature schemes, for named senders and named payers | Works on a devnet | [End-to-end runner, 69 of 69 steps including the key registry](reports/devnet-e2e-all-schemes.md); in-memory sequencer, batcher, L1 and verifier tests for the first two |
| Falcon-512 public key registry: register a key once, then send the signature alone | Works on a devnet, from the runner, the load test and the playground | Runner steps, load runs to 10,000 TPS offered, browser drive; independent review, findings fixed |
| SHRINCS | **Not implemented** | No Rust implementation matched the specification's test vectors |
| Verify precompiles at `0x…0201`, `0x…0202`, `0x…0203` and `0x…0205` | Works on a devnet | Same runs; independent reviews, findings fixed |
| Sequencer signing unsafe blocks with a PQ key (gossip envelope `v5`) | Works on a devnet with either scheme | Followers import every block; load tests under both |
| Privileged L2 addresses held by PQ keys | Works on a devnet as an opt-in mode | Former secp256k1 owner rejected, leanSPHINCS owner accepted |
| M-of-N accounts over any mix of schemes, with weights and owner rotation (configuration hash onchain); 2-of-2 also as a Solidity contract | Work on a devnet | Same runs, and the playground in a browser. **Pool-level review findings open (section 6)** |
| Aggregating leanSPHINCS signatures into a STARK | Measured, and run as a service against real devnet blocks. **Not part of consensus** | Scaling report; `base-pq-aggregator` |
| Recovering a secp256k1 account with a proof of seed ownership | Works on a devnet, driven from the playground. **Pool and payer-RPC review findings open (section 6)** | [Devnet run](reports/devnet-recovery.md): proof in 87 s, old key rejected afterwards |
| Playground website | Works in headless Chrome against the devnet: every scheme, M-of-N with rotation, and generating and submitting a recovery proof | Driven through every tab; the owner also used it by hand and found two defects, both fixed |
| Load-test workloads, CLI, devnet modes | Work | Used for everything above |

## 2. Recommendations

### Sequencer p2p signing key: Falcon-512

| | Falcon-512 | leanSPHINCS |
|---|---|---|
| Signing one block | 0.13 ms | 127 ms, 64% of a 200 ms slot on one thread |
| Extra bytes per gossiped block | about 1.5 KB | about 7.7 KB |
| When followers see a block | unchanged from secp256k1 | about 130 ms later |
| Under CPU contention on the sequencer | follower delay p99 0.56 s | follower delay p50 1.1 s, p99 7.0 s |

Both keep the chain at 200 ms blocks when the sequencer has the CPU to itself. leanSPHINCS has no slack:
once signing takes longer than the block interval the backlog only grows. Its advantage is that it rests on
hash security alone, where Falcon-512 rests on lattice assumptions and needs careful floating-point
signing. That trade favours leanSPHINCS only where signing is rare. If leanSPHINCS were ever required here,
signing would first have to move off the network event loop.

### User accounts: offer both, default to Falcon-512

Falcon-512 costs 18 times the L1 data of a secp256k1 transfer and about twice the gas; leanSPHINCS costs 89
times the data and about six times the gas, and takes 127 ms to sign. leanSPHINCS is the conservative choice
for keys that sign rarely, and is the only one of the two that can be aggregated today.

### Privileged addresses: leanSPHINCS, then 2-of-2

Owners and admins sign rarely, so size and signing time do not matter and hash-only security is worth
having. Move them to 2-of-2 configurable accounts once that code has cleared review.

### 2-of-2 accounts: native, not a contract

The native account cost 60,128 gas for a Falcon-512 2-of-2 transfer against 116,184 for the Solidity
contract, and 162,472 against 410,304 for leanSPHINCS (both recorded with leanSPHINCS verification at
6,000). Keep the contract as the reference for what the precompiles cost to use from Solidity.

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

### Aggregation: off the block path, leanSPHINCS only, and not yet

- Keep signatures in unsafe blocks. Followers verify them natively in about 0.13 ms each, and nothing
  waits for a prover. Use a proof only where bytes are expensive: the L1 batch and stored history.
- It pays for leanSPHINCS above about 38 signatures per proof. At 1,000 per proof a transaction costs about
  420 bytes of L1 data instead of 7,876.
- One 16-core machine proved up to about 970 signatures per second, and a block's worth of up to 128
  signatures in 200 ms. Memory, about 11 MB per signature, limits batch size before time does.
- It cannot be switched on without a consensus change: the transaction hash covers the signature today.
  That change (signatures as a sidecar, as blobs are) was designed but not attempted.
- Falcon-512 cannot be aggregated with leanVM. Registering its public key onchain once cuts its L1 data
  by more than half and needs no prover (next section).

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
- **Node identity and transport** (libp2p, discv5 and devp2p keys, Noise and RLPx key exchange) are
  classical and were not touched.

**Accounts and transactions**

- **secp256k1 remains valid everywhere.** Legacy, EIP-1559 and EIP-7702 transactions, the bare
  Base-transaction paths, and the validity-predicate sidecar accept only secp256k1. There is no chain-wide
  switch to retire it, which Buterin's recovery proposal also calls for.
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
- **The second round of block-signing fixes has not been re-reviewed.**
- **The recovery prover's zero-knowledge claim** rests on the builder's reading of RISC Zero's source and
  documentation; it was not checked independently, and RISC Zero itself calls the property unproven. The
  program identifier pinned in the node comes from a non-reproducible macOS build.
- **Signature aggregation is not in consensus.** Recursive merging of proofs was measured only under heavy
  machine load.
- **Load tests ran with the load generator, another benchmark and a mainnet node on the same machine.**
  Latencies are indicative. The devnet's L1 posts one blob per block, far less than mainnet.
- **No cryptographic review** of `fn-dsa`, `lean_sphincs`, leanVM or RISC Zero was done; Falcon-512 signing
  here derives its randomness deterministically from the key and message.
- **Not run:** a multi-sequencer devnet, the local Podman devnet, and workspace-wide tests (only the
  suites that touch this work, plus a workspace-wide compile check on Linux).
