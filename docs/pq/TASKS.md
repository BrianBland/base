# Post-quantum Base prototype: live task log

Live status of every task in the post-quantum (PQ) Base prototype: PQ transaction signatures
(leanSPHINCS, Falcon FN-DSA-512), PQ precompiles, PQ sequencer p2p signing, STARK aggregation and
seed-ownership recovery. Updated by the orchestrator at each phase boundary.

Status: `planned` | `running` | `complete` | `cancelled` | `blocked`.
Branch: `bb/implement-post-quantum-base-transaction-signature-schemes` on `github.com/BrianBland/base`.

## Phase 0: fact finding

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| R1 | Map Base transaction (0x79) auth pipeline end to end | scout | complete | Auth blobs are unmetered and inside the tx hash; 65-byte k1 assumed in ~15 call sites |
| R2 | Map precompile registration, fork gating, benches | scout | complete | Two precompile tables (revm and evm2); no stateless Base precompile exists yet |
| R3 | Map consensus p2p block signing and unsafe block signer | scout | complete | Envelope hard-codes a 65-byte signature prefix; signer identity is a 20-byte address read from L1 |
| R4 | Map devnet, genesis, system addresses, load-test tooling | scout | complete | Full stack needs Docker; `zenith` devnet mode is the experimental gate |
| R5 | External: leanVM/leanSPHINCS, fn-dsa, zkVM options for seed proof | scout | complete | leanVM guest language has Keccak only: no SHA-512 or secp256k1 |
| Q1 | Clarifying questions to owner (devnet runtime, 2-of-2 model, zkVM) | orchestrator | complete | See Decisions. Docker and devbox SSH are still unreachable from the agent sandbox |

## Phase 1: core (in scope)

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| S1 | Design spec `docs/pq/SPEC.md` (wire formats, addresses, gas, activation) | orchestrator | complete | Sections 1-7 and 9. Section 8 (aggregation, recovery) waits on X1a and X2a. Gas constants are provisional until M1 |
| S2 | Register `PqTransactionAuth`, `PqVerifyPrecompiles`, `PqBlockSigning` under `Zenith` | orchestrator | complete | `base-common-genesis` tests pass (120) |
| C1 | `base-common-pq` crate: leanSPHINCS + Falcon-512 keygen/sign/verify, address derivation, benches vs k1 | builder (Opus 5.5) | complete | Orchestrator re-ran: 10 tests pass, `no_std` check and clippy clean. leanSPHINCS matches the upstream known-answer vector. First bench numbers below are noisy |
| C2 | Base transaction PQ authenticators (sender and payer), intrinsic gas, txpool, builder, RPC | builder (Opus 5.5) | complete | `70b8bf5eaa`, first-round review fixes in `08d114b03b`. Second-round findings are tracked under C6 |
| C3 | PQ verify precompiles (leanSPHINCS, Falcon-512), plus the Solidity 2-of-2 account | builder (GPT Sol 6.2) | complete | Committed `f73a6e733a`. Review (Claude Fable): OK with notes, no P0/P1. Gas is still the provisional 3,000 / 6,000 until M1. 2-of-2 `execute` costs 91,080 gas (Falcon) and 338,240 (leanSPHINCS) including calldata, unoptimized bytecode. Notes: evm2 harnesses do not use the Base precompile table; fixture bytecode is not rebuilt in CI |
| C4 | PQ unsafe block signer: gossip envelope `v5`, sequencer signing, validation, devnet wiring | builder (Opus 5.5) | complete | `6919f7b8e1`; review fixes `8cbcdd5b45` and `737dde0bf9` (second round not yet re-reviewed). Verified on the devnet with a Falcon-512 sequencer |
| C5a | System address quantum-exposure audit | builder (Opus 5.5) | complete | [Report](reports/system-addresses.md). Read-only; nothing built or run. Orchestrator confirmed the cited lines for the owner argument, vault recipients, LOCAL withdrawal network and activation admin. Role mapping inside the forked `op-deployer` and predeploy access control are inferred, since that code is not in this repo |
| C5b | Opt-in devnet mode with PQ L2 owner (ProxyAdmin owner, four fee-vault recipients) and activation admin, plus a check script | builder (Opus 5.5) | complete | `b5f7abc4e5`. Roles move at runtime right after start, because the deployer assigns them all to one owner that also holds L1 roles. Verified on the devnet: the former owner is rejected and the leanSPHINCS owner can act |
| C6 | Configurable accounts (Tempo model): config-hash precompile `0x8130…aa03`, multi-owner auth, `updateConfig`; plus the C2 review fixes | builder (Opus 5.5) | complete, lesser findings open | `08d114b03b`; first-round review fixes (the strippable signature, the overflow, six lesser) in `35b989a140`, confirmed by a second review; second-round lesser findings (pool race, predicates) tracked under X2 |
| FIX-C4 | Review fixes for PQ block signing (7 findings) | builder (Opus 5.5) | complete | `8cbcdd5b45` |
| FIX2-C4 | Second-round fixes for PQ block signing (3 findings) | builder (Opus 5.5) | complete | `737dde0bf9`. The secp256k1 key flag had the same leak and got the same fix |
| V1 | Workspace-wide validation on Linux | orchestrator | complete for `08d114b03b` | Workspace check passes; every PQ suite run on the devbox passes, including the in-memory end-to-end tests. `base-common-precompiles` tests need `--all-features` and were not re-run with it |
| T1A | End-to-end action tests (in-memory sequencer, batcher, L1, verifier) for PQ transactions, payer, precompiles, 2-of-2 contract, PQ-signed unsafe blocks; L1 DA measurements | builder (GPT Sol 6.2) | complete | Committed `4443e7d202`. Builder reports 11 PQ cases pass, fail with Zenith off, and the verifier rejects an injected pre-Zenith batch. Not yet re-run by the orchestrator. [DA report](reports/da-measurements.md) |
| W1 | PQ playground website: in-browser keys (WebAssembly from the node crates), faucet, PQ transactions, precompiles, 2-of-2, recovery tab | builder (Opus 5.5) | complete | `5a41ec93e8`, under `etc/tools/pq-playground*`. Driven through every tab in headless Chrome against the devnet: keys, faucet, PQ send, precompiles, Solidity and native 2-of-2 all worked; the recovery tab stops at "prover not configured". In the browser leanSPHINCS signs in 127 ms |
| T1B | `base-pq` CLI and an end-to-end devnet runner; configurable accounts in the shared crate and the playground | builder (GPT Sol 6.2) | complete | `11a0db1638`. The runner passed 42 of 42 steps on two devnets |
| C7 | Load-test workloads for named secp256k1, Falcon-512, leanSPHINCS and 2-of-2 senders | builder (GPT Sol 6.2) | complete | `dd63e6efd2`, per-scheme gas ceilings in `f8308d91c9`. Runs against the devnet |

## Phase 2: stretch

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| X1a | Measure leanVM leanSPHINCS aggregation (prove time, proof size, memory, verify) | builder (GPT Sol 6.2) | complete | [Report](reports/leanvm-aggregation.md). Orchestrator spot-checked the N=500 row against the raw log. All timings taken at load average 13 to 42 on 14 cores, so they are upper-ish bounds, not capacity |
| X1b | leanVM aggregation scaling on the quiet 16-core devbox | builder (GPT Sol 6.2) writes the script, orchestrator runs it | complete | Three rounds: size sweep, thread scaling, concurrent provers, recursion and verification. Five concurrent-prover cases were not measured. Reports: `reports/leanvm-aggregation.md`, `reports/leanvm-aggregation-devbox.md` |
| X1c | Off-path aggregation service `base-pq-aggregator`: follows a chain, proves each window of leanSPHINCS signatures, reports lag and byte savings | builder (GPT Sol 6.2) | complete, devnet run pending | `9896302028`. Own workspace (leanVM needs a newer Rust). Builder's tests pass |
| X1 | Signature segregation in consensus (signatures out of the transaction hash, sidecar in gossip, proof in the L1 batch) | none | not started | Design in SPEC section 8.1. Touches transaction encoding, the pool, the engine API, gossip, the batcher and derivation; not attempted in this prototype |
| X2a | Spike: leanVM proof of BIP-32 derivation (SHA-512 in zkDSL, Schnorr link, zero-knowledge check) | builder (Opus 5.5) | complete | [Report](reports/seed-recovery-spike.md). The circuit works and is cheap; leanVM does not hide the witness. Owner decision needed, see Open decisions |
| X2b | Choose a witness-hiding, hash-based prover for seed ownership and prove the BIP-32 statement end to end | builder (Opus 5.5) | complete on the Mac, devbox run in progress | [Report](reports/seed-recovery-zk.md). RISC Zero 3.1.0 succinct receipt: hiding is implemented and documented as a target but **unproven**, with an open upstream advisory. None of SP1, OpenVM 2, ZisK, Airbender, Pico or Stwo documents hiding before an elliptic-curve wrap. Seed-to-address proof: 938 k cycles, 223 KB, verifies in 13 ms; proving took about 3 minutes on the loaded Mac. Mnemonic proof: 63.7 M cycles, estimated 2.5 to 3 hours on the Mac, not run. The prover does not build for the browser |
| X2 | secp256k1 account recovery transaction verified by the node (authenticator `0x…aa04`, one-time, retires the secp256k1 key) | builder (Opus 5.5) | works on the devnet, lesser findings open | `35b989a140`, fixes `b3ecdb72a5`. First review: 4 P0 (proof not bound to the transaction; crash on a malformed proof; old-key authority through deposits and delegation; validity depending on a build flag) and 5 P1. Second review: all P0 resolved, 6 lesser findings open (proof-byte malleability, estimation and payer-RPC code check, some checks after verification, a pool race, predicates in the default mode, two weak tests). [Devnet run](reports/devnet-recovery.md): recovered from the playground, old key rejected, batch derived from L1 |
| X3 | Add SLH-DSA-SHA2-128s, SHRINCS and P-521 as schemes for transactions, account owners and precompiles | builder (Opus 5.5) | complete except SHRINCS; reviewed | `9ed9b3ea5e`: SLH-DSA-SHA2-128s (`0x…0203`, 103,000 gas) and P-521 (`0x…0205`, 101,000 gas; classical). SHRINCS cancelled: neither Rust implementation matches the specification's vectors (one fails all five stateful vectors, the other implements a different spec); `0x…0204` reserved. Gas measured on a loaded Mac. Review: P-521 accepted a forbidden compact key encoding (fixed `2c5b6df611`); SLH-DSA worst-case verification cost not measured, price may be low. Runs on the devnet |
| X2C | Spike: can the recovery proof be generated in a browser, and can it be smaller | builder (GPT Sol 6.2) | complete | [Report](reports/wasm-prover-feasibility.md). Plonky3 with hiding runs in WebAssembly; stand-in circuits only. Smallest 100-bit proof 253 KB |
| T2 | Every scheme and configurable M-of-N accounts in the playground, CLI and end-to-end runner | builder (Opus 5.5) | complete; page not driven in a browser | `4a0d331ba1`, Send-tab gas fix `4548be9e17`. [Devnet run](reports/devnet-e2e-all-schemes.md): 63 of 63 runner steps, including 2-of-3 across three schemes and a weighted account |
| FIX3 | Second-round recovery findings, and leanSPHINCS verification gas to the measured 17,000 | builder (GPT Sol 6.2, stopped by its provider's content filter; finished by Opus 5.5) | complete | `58d4766f47`. Third review: no P0, 3 P1 in the pool and payer RPC |
| FIX4 | Third-round findings in the pool and payer RPC | builder (Opus 5.5) | complete; findings open | `bd9e695d83`. Fourth review: no P0; 5 new P1 (work before rejection and two missing pre-checks in the payer RPC; two ways to lock new configurable-account senders out of the pool). Review loop stopped here; open items listed in REPORT section 6 |
| M3 | Re-measure SLH-DSA and P-521 verification on the devbox and reprice | orchestrator | complete | `1cacccd745`: SLH-DSA 175,000 (worst case computed from a measured average), P-521 161,000 |
| M4 | Faster P-521 verification (owner request): `aws-lc-rs` on native builds, repriced | builder, orchestrator | complete | `14869184d6` and the repricing commit: 161,000 to 40,000 gas (252 µs devbox, 217 µs Mac through the precompile) |
| M5 | Last devnet learnings: Falcon-512 ceiling at 200 ms, disk growth per scheme, follower catch-up | orchestrator | complete | `255f13e253`: ceiling is the data-availability footprint (723 Falcon-512 transfers per 400M-gas block) |
| C8 | Falcon-512 public key registry (owner request): precompile `0x…aa05`, signature-only auth | builder, orchestrator | complete | `9b6b5afce0`, review fixes `2736763e5e` (separate signing digest for the key-omitted form), tools `fd2643507e`; Linux validation passed; devnet: runner 69 of 69, load to 10,000 TPS offered, playground driven in a browser |
| R5 | Independent reviews of the key registry and of the P-521 backend switch | code-reviewer | complete | registry: 1 funds finding, fixed; P-521: no P0 or P1 |

## Phase 3: devnet, measurement, docs

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| E1 | Full devnet run exercising every feature | orchestrator | complete for what is built | secp256k1, Falcon-512 and leanSPHINCS sequencers; PQ system addresses; every transaction feature (42 of 42 runner steps); playground in a browser; [account recovery](reports/devnet-recovery.md). New schemes and M-of-N demos to run when built |
| M1 | Per-operation measurements and suggested gas prices | orchestrator | complete, constants not yet changed | [MEASUREMENTS.md](MEASUREMENTS.md). Suggested: Falcon-512 verification 3,000, leanSPHINCS 17,000. The code still has 3,000 and 6,000 |
| M2 | Scaling impact vs classical (block building, 200ms viability, p2p, storage) | orchestrator | complete | Load matrix with and without the batcher's data throttle, under Falcon-512 and leanSPHINCS sequencers. [MEASUREMENTS.md](MEASUREMENTS.md) sections 5, 6 and 9 |
| M3 | L1 impact: DA pre/post aggregation, batch timing | orchestrator | complete | [MEASUREMENTS.md](MEASUREMENTS.md) section 4, [REPORT.md](REPORT.md) section 4. Post-aggregation figures are computed, not run |
| D1 | Recommendations and "other areas to modify" report | orchestrator | first version written | [REPORT.md](REPORT.md). To update when account recovery and the review fixes land |

## Decisions

| Date | Decision | Source |
|---|---|---|
| 2026-12-07 | Devnet runs in both places: local Docker/Podman for functional end-to-end, the perf devbox for scaling and 200ms measurements | owner |
| 2026-12-07 | 2-of-2 accounts follow the Tempo configurable-account model (onchain configuration hash, transaction carries the preimage and owner signatures), alongside a Solidity account that uses the precompiles | owner |
| 2026-12-07 | Seed-ownership recovery proofs use leanVM | owner, superseded |
| 2026-12-07 | Seed-ownership recovery needs a prover that hides the witness with cheap verification; proving may be slow if it runs locally. leanVM is out for this because its proofs are not zero knowledge | owner |
| 2026-12-07 | Add a PQ playground website (in-browser keys, faucet, signing, 2-of-2, seed proof) | owner |
| 2026-12-07 | Recovery prover stays RISC Zero for the prototype, behind a pluggable verifier; owner noted it may not matter for a proof of concept | owner |
| 2026-12-07 | Add SLH-DSA, SHRINCS and P-521; make the demos configurable M-of-N; generate recovery proofs from the playground | owner |
| 2026-12-07 | Asked: register Falcon keys once; prove in the browser; smaller recovery proofs. Answered in REPORT section 2; key registry designed, awaiting a decision to build | owner |
| 2026-12-07 | PQ features activate with the existing genesis-only `Zenith` gate (`just devnet up zenith`) instead of a new upgrade | orchestrator |
| 2026-12-07 | Falcon uses `fn-dsa` 0.4 (Pornin); leanSPHINCS uses `lean_sphincs` from leanVM pinned at `b813e679` | orchestrator |

## Stretch findings so far

### Aggregation (X1a), leanVM experimental prover, 14 threads, rate 1/2

| leanSPHINCS signatures | Prove (median of 3, noisy) | Peak RSS | Proof bytes | Raw signature bytes replaced | Verify |
|---|---|---|---|---|---|
| 1 | 53 ms | 0.3 GB | 236,304 | 7,740 | 5.4 ms |
| 32 | 192 ms | 0.6 GB | 259,008 | 247,680 | 7.0 ms |
| 128 | 398 ms | 1.7 GB | 289,888 | 990,720 | 5.8 ms |
| 500 | 1.66 s | 5.7 GB | 289,680 | 3,870,000 | 7.7 ms |
| 2,000 | 10.3 s | 12.5 GB | 325,984 | 15,480,000 | 10.8 ms |

What this supports:

- **Same-block aggregation does not fit 200 ms blocks.** Only batches of about 32 or fewer proved inside
  200 ms, with no time left for anything else, and one 2-to-1 recursive merge alone took 196 ms. The proof
  for block B has to arrive after B.
- **Data availability break-even is about 38 signatures.** One proof is 236 to 326 KB whatever the batch
  size, and a leanSPHINCS signature is 7,740 bytes. Below about 38 signatures per proof, aggregation makes
  the block larger.
- **Per-transaction bytes at 500 per proof:** about 611 (32-byte key plus a 579-byte share of the proof),
  against 7,772 for raw leanSPHINCS, 1,563 for Falcon-512 (666-byte signature plus 897-byte key, which
  leanVM cannot aggregate) and 65 for secp256k1.
- **Prover throughput caps leanSPHINCS at roughly 200 to 300 signatures per second** per 14-core prover on
  this machine (500 in 1.66 s, 2,000 in 10.3 s), and memory grows to 12.5 GB at 2,000.
- **Verification gets cheaper:** 6 to 11 ms per proof against a measured 97 µs per signature natively, so a
  proof wins above roughly 100 signatures.
- Proving is serialized inside one process by a global lock, and the first proof in a process pays about
  0.5 s to compile the guest.

Proposed design, not yet reviewed or implemented: signatures travel next to block B as a sidecar that is not
part of the block hash, so followers verify natively at once; a later block carries the proof for B's
signatures; the sidecar is then dropped and never reaches L1. This avoids the reorg risk of blocks that
nobody can check until the proof lands.

### Seed-ownership recovery (X2a)

- **Blocker: leanVM proofs are not zero knowledge.** Upstream says so ("leanVM is not (yet) zk",
  `doc/leanvm/body/01-introduction.tex:13`) and Merkle leaves are unsalted
  (`crates/stable_prover/pcs/src/merkle.rs`); the orchestrator confirmed both lines. The spike's further
  claims (deterministic prover, about 0.9 Mbit of linear equations on the witness per proof) are cited in
  its report and not independently checked. Nobody has shown the secret can actually be recovered from a
  proof; nothing guarantees it cannot.
- **Cost is fine for one derivation step.** One hardened BIP-32 step (HMAC-SHA512 plus addition mod n,
  BIP-32 test vector 1 passes) is 1.2 M cycles, about 0.4 s to prove, a 291 KB proof and about 20 ms to
  verify. Adding a Schnorr link takes it to 1.7 M cycles.
- **The full mnemonic statement is expensive.** PBKDF2 with 2,048 iterations is about 4,114 SHA-512
  compressions, an estimated 1.25 billion cycles: about 30 proofs (about 9 MB) and minutes of proving
  without recursion, and leanVM's recursion only accepts its own aggregation guest. Estimated, not run.
- Design gaps the spike found: on `m/44'/60'/0'/0/0` the address key is a non-hardened child, so the proof
  must also output the chain code; the guest lacks the `IL < n` and `k != 0` checks.

### System addresses (C5a)

- **Broken by a quantum attacker: 6 roles, all traced to two keys.** The sequencer key (Anvil #5) is both the
  unsafe block signer and the activation-registry admin, and every block it signs publishes its public key.
  One owner key (Anvil #0, inferred) is the L2 ProxyAdmin owner, which can upgrade every predeploy, and the
  recipient of all four fee vaults.
- **Already resistant:** the L1 attributes depositor and upgrade-deployer constants (keyless, about 2^80
  work under Grover), and deposits, system transactions and coinbase payment, which the node enforces
  without a signature.
- **One argument fixes five slots:** `etc/docker/everest-contracts/deploy.go:85` passes the owner that
  becomes the ProxyAdmin owner and every vault recipient. The devnet vaults pay out on L2, so no L1 change
  is needed.
- **Gap found:** the validity-predicate sidecar signature accepts secp256k1 only, so PQ senders cannot use it.

Decisions taken by the orchestrator (say so to change any):

| Question | Decision | Why |
|---|---|---|
| Key type for the L2 owner and activation admin | Single-key leanSPHINCS address now; move to a 2-of-2 configurable account when C6 lands | These roles sign rarely, so 104 ms signing and 7.7 KB signatures cost nothing, and leanSPHINCS rests on hash security alone |
| PQ unsafe block signer address written into the L1 `SystemConfig` genesis value | Proceed | It is a 20-byte value in devnet genesis, not an L1 contract change |
| PQ-owned roles cannot act before Zenith (block 100 in `zenith` mode) | Accept for the devnet | Nothing needs the admin in that window |
| Prefunds | Fund PQ accounts in addition to the Anvil accounts | Existing tests and tools keep working |
| Validity-predicate sidecar for PQ senders | Leave secp256k1-only and document it | Outside the features asked for |

## Open decisions

| Decision | Options | Default if no answer |
|---|---|---|
| Seed recovery prover, given leanVM has no zero knowledge | (1) Build the recovery transaction on leanVM anyway for one hardened step, documented as unsafe for production until leanVM gains hiding. (2) Move the same circuit to a prover that hides the witness. (3) Drop recovery from the prototype | (1), started after C2 lands. The transaction type and verifier hook are the same either way. **Resolved:** option (2), RISC Zero 3.1.0 behind a pluggable verifier; the owner said the choice matters little for a prototype |

## Aggregation scaling on the devbox (X1b round 1)

leanVM at `b813e679`, experimental prover, rate 1/2, AMD Ryzen AI Max+ 395 (16 cores, 32 threads, AVX-512),
median of 5, load average 2.3 to 12 from the live mainnet node. Full tables, fits and method:
[report](reports/leanvm-aggregation-devbox.md). Recursion and verification detail are not yet measured.

| leanSPHINCS signatures | Prove, 32 threads | Prove, 16 threads | Peak memory | Proof bytes | Verify |
|---|---|---|---|---|---|
| 1 | 37 ms | 33 ms | 0.3 GB | 236,304 | 7.4 ms |
| 32 | 89 ms | 90 ms | 0.6 GB | 259,008 | 7.8 ms |
| 64 | 121 ms | 139 ms | 1.0 GB | 278,336 | 7.9 ms |
| 128 | 200 ms | 297 ms | 1.7 GB | 289,888 | 8.2 ms |
| 256 | 354 ms | 432 ms | 3.3 GB | 299,328 | 8.0 ms |
| 512 | 669 ms | 954 ms | 6.1 GB | 312,496 | 8.2 ms |
| 1,024 | 1.32 s | 1.45 s | 11.7 GB | 334,736 | 8.4 ms |
| 2,048 | 2.57 s | 2.85 s | 22.9 GB | 346,624 | 8.7 ms |
| 4,096 | 4.92 s | 5.21 s | 46.4 GB | 361,520 | 9.0 ms |

- **Proving time is linear in the number of signatures** above about 128: fitted exponent 0.93 to 0.96 on
  32 threads over 128 to 4,096, about 1.2 to 1.3 ms per signature. Below 128 a fixed cost of about 35 ms
  dominates.
- **Memory is close to linear:** fitted exponent 0.94, about 11.2 MB per signature, but it moves in steps:
  4,000 signatures need 35 GB and 4,096 need 46 GB.
- **Proof size grows logarithmically:** about 14.6 KiB per doubling from 128 to 4,096 signatures. The
  public claims the verifier also needs grow linearly: 17 + 64 bytes per signature.
- **Verification grows slowly:** 7.4 ms for one signature, 9.0 ms for 4,096 (about 0.2 ms per doubling).
  The data do not show whether the law is logarithmic.
- **Threads inside one proof scale poorly past 8.** At 512 signatures: 5.27 s on 1 thread, 1.03 s on 8,
  0.67 s on 32, so 32 threads give 7.9 times one thread. One thread alone proves about 86 to 111
  signatures per second.
- **Splitting the machine across processes does not help (round 2).** 16 single-thread provers running at
  once each take about twice as long as one alone, for 775 signatures per second in total. Every layout of
  the 32 threads over 1 to 16 processes landed between about 580 and 970 signatures per second; the best
  measured was 4 processes of 8 threads at 512 signatures each (973 per second, 22 GB). On this
  machine more threads or more processes stopped helping; the measurements do not isolate the cause
  (memory bandwidth is a guess) and do not show how throughput scales across machines.
- **One prover on this machine sustains about 800 signatures per second**, and a block's worth of up to 128
  leanSPHINCS signatures is proven in 200 ms, one block time after the block exists.

## Load on the devnet: first finding (M2)

Falcon-512 sequencer devnet, release build, 200 ms blocks, 30 s runs from the devbox itself. Another
session's benchmark was running on the same machine, so absolute latencies are indicative.

| Workload | Offered | Confirmed | Block latency p50 / p99 | Note |
|---|---|---|---|---|
| Named secp256k1 | 1,000 TPS | 100% of 30,002 | 129 ms / 202 ms | clean |
| Falcon-512 | 1,000 TPS | 70% of 9,880; 132 TPS achieved | 4.8 s / 30 s | DA throttle engaged within seconds |
| Named secp256k1, afterwards | 3,000 TPS | 113 TPS achieved | 35 s / 82 s | still throttled |
| leanSPHINCS, 2-of-2, Falcon-512 again | n/a | did not start | n/a | calibration transaction never included |

**The batcher's data-availability throttle starves PQ transactions.** The batcher tells the block builder to
cap block and transaction data size once the data it has not yet posted to L1 exceeds 3.2 MB, tightening to
a floor at 12.8 MB. Falcon-512 at 1,000 TPS produces 1.6 MB of incompressible data per second, so the cap
engaged in about two seconds and reached a per-transaction limit of about 1.1 KB, below the size of **any**
PQ transaction (Falcon-512 1,662 bytes, leanSPHINCS 7,872). From then on no PQ transaction could be
included, while 112-byte secp256k1 transactions still could. The devnet posts one blob per L1 block, so
the backlog would have taken tens of minutes to drain.

By its documented defaults the same mechanism caps a block at 130,000 bytes of data even with no backlog
(at most about 81 Falcon-512 or 16 leanSPHINCS transactions per 200 ms block; not observed separately), and
once any throttling is active it caps a transaction at 20,000 bytes, so an account-recovery transaction
(about 225 KB) could not be included.

This is a real scaling limit, not a devnet quirk: L1 data, not signature verification, is the first thing
PQ transactions exhaust. The load matrix is being repeated with the throttle disabled to measure the
sequencer's own limits.

## L1 data per transaction (T1A)

Production batcher, single batches, Brotli quality 9, 100 distinct transfers per batch, measured through the
in-memory sequencer, batcher, L1 and verifier.

| Transaction | Raw bytes | Bytes posted to L1 | Against EIP-1559 | Transactions per blob |
|---|---|---|---|---|
| EIP-1559 transfer, secp256k1 | 112 | 88.6 | 1× | 1,467 |
| Base transaction, bare secp256k1 | 123 | 87.7 | 1× | 1,482 |
| Base transaction, named secp256k1 | 163 | 109.1 | 1.2× | 1,192 |
| Base transaction, Falcon-512 sender | 1,663 | 1,600.3 | 18× | 81 |
| Base transaction, secp256k1 sender + Falcon-512 payer | 1,729 | 1,665.4 | 19× | 78 |
| Base transaction, leanSPHINCS sender | 7,872 | 7,875.9 | 89× | 16.5 |

PQ signatures and keys do not compress. Computed, not run: leanSPHINCS with signatures replaced by one
290 KB proof per batch is 3,029 bytes per transaction at 100 per batch, 419 at 1,000 and 158 at 10,000;
Falcon-512 with public keys registered once is 766.

## Measurements on the devbox (M1, first pass)

AMD Ryzen AI Max+ 395, criterion, commit `6919f7b8e1`, one run, 1-minute load average 5.8 to 8.3 from the
live mainnet node and a concurrent build. A second run at load 3 to 4 agreed within 4%.

| Operation | secp256k1 | Falcon-512 | leanSPHINCS |
|---|---|---|---|
| Verify (secp256k1: recover) | 23.1 µs | 7.7 µs | 134.9 µs |
| Sign | 15.3 µs | 135.1 µs | 126.8 ms |
| Key generation | n/a | 2.56 ms | 66.8 ms |

On this CPU Falcon-512 verification is about 3 times cheaper than `ecrecover` and leanSPHINCS about 5.8
times dearer. By time alone that puts the verify precompiles near 1,000 gas (Falcon-512) and 17,500 gas
(leanSPHINCS) against `ECRECOVER`'s 3,000, before the per-byte data charge. The provisional 3,000 and 6,000
in the code will be replaced once the precompile-entry benchmark has run on both machines.

## Early measurements on the Mac (noisy)

Criterion medians from the C1 builder on an Apple M4 Max. Other builds were running (1-minute load average
between 16 and 28 on 14 cores) and the load was not recorded per benchmark, so treat these as rough and
expect M1 to replace them with quiet-machine numbers.

| Operation | secp256k1 | Falcon-512 | leanSPHINCS |
|---|---|---|---|
| Verify (k1: recover) | 17.1 µs | 13.3 µs | 119.4 µs |
| Sign | 14.3 µs | 127.9 µs | 104.4 ms |
| Key generation | n/a | 4.3 ms | 47.5 ms |
| Signature bytes | 65 | 666 | 7,740 |
| Public key bytes | recovered | 897 | 32 |

## Closed out

The devnet was taken down and the devbox's experiment lock released after the last run (`fd2643507e`).
Nothing of this work is running on the devbox or on the Mac: no containers, tunnels, playground server or
headless browser. The mainnet node, L1 clients and other containers on the devbox were not touched.

Left on the devbox, under `~/work/pq-base` (160 GB, of which 152 GB is the validation clone's build
directory): the clones, scripts, logs and load-test results. Also left: the devnet container images
(`base:local`, `devnet-setup:local-v2`, `op-batcher:local`), and the Rust `stable` toolchain installed for
the aggregator, with no default toolchain set, as it was found.

Not done, by the owner's decision or for lack of time: further transaction-pool and payer-RPC hardening
(open findings in `REPORT.md` section 6), SHRINCS, signature aggregation inside consensus, a
multi-sequencer devnet, and a local Podman devnet.

## Blockers

| Blocker | Observed | Needs |
|---|---|---|
| Local containers | Resolved: Podman is up (10 CPU, 15.5 GB) | |
| Perf devbox | Resolved: reachable with `/usr/bin/ssh` (the Homebrew `ssh` fails with "No route to host" on this Mac). 16 cores / 32 threads, 125 GiB. The experiment lock was released at the end; the live mainnet node was never touched | |
| Subagent sandboxes | Builders cannot open connections to the devbox or Podman | Builders write scripts; the orchestrator runs them |
| Mac cannot build `sqlx` dependents | `sqlx_macros` fails to load ("mis-aligned LINKEDIT string pool") in every checkout, including the primary one | Node binaries and workspace-wide checks run on the devbox |

## Cancelled

None.
