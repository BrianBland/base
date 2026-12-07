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
| C2 | Base transaction PQ authenticators (sender and payer), intrinsic gas, txpool, builder, RPC | builder (Opus 5.5) | running | |
| C3 | PQ verify precompiles (leanSPHINCS, Falcon-512) with measured gas, plus the Solidity 2-of-2 account | builder (GPT Sol 6.2) | running | |
| C4 | PQ unsafe block signer: gossip envelope, sequencer signing, validation, devnet wiring | builder (Opus 5.5) | running | |
| C5a | System address quantum-exposure audit | builder (Opus 5.5) | complete | [Report](reports/system-addresses.md). Read-only; nothing built or run. Orchestrator confirmed the cited lines for the owner argument, vault recipients, LOCAL withdrawal network and activation admin. Role mapping inside the forked `op-deployer` and predeploy access control are inferred, since that code is not in this repo |
| C5b | Devnet changes from the audit: PQ L2 owner (ProxyAdmin owner and four fee-vault recipients), activation admin off the sequencer key, PQ prefunds | builder | planned | needs C2 (PQ accounts must be able to transact) and C4. Also fix the two `etc/systems` call sites that hard-code Anvil #5 as admin |
| C6 | Configurable accounts (Tempo model): config-hash precompile `0x8130…aa03`, multi-owner auth, `updateConfig` | builder | planned | needs C2. Spec section 4 |
| C7 | Client tooling: PQ wallet CLI and load-test PQ signers | builder | planned | needs C2 |

## Phase 2: stretch

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| X1a | Measure leanVM leanSPHINCS aggregation (prove time, proof size, memory, verify) | builder (GPT Sol 6.2) | complete | [Report](reports/leanvm-aggregation.md). Orchestrator spot-checked the N=500 row against the raw log. All timings taken at load average 13 to 42 on 14 cores, so they are upper-ish bounds, not capacity |
| X1 | leanVM STARK aggregation of leanSPHINCS Base transaction signatures in blocks | builder | planned | needs X1a, C2 |
| X2a | Spike: leanVM proof of BIP-32 derivation (SHA-512 in zkDSL, Schnorr link, zero-knowledge check) | builder (Opus 5.5) | complete | [Report](reports/seed-recovery-spike.md). The circuit works and is cheap; leanVM does not hide the witness. Owner decision needed, see Open decisions |
| X2 | secp256k1 EOA recovery transaction with STARK proof of seed phrase ownership | builder | planned | needs X2a |

## Phase 3: devnet, measurement, docs

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| E1 | Full devnet run exercising every feature | builder | blocked | See Blockers |
| M1 | Per-operation measurements and suggested gas prices | builder | planned | |
| M2 | Scaling impact vs classical (block building, 200ms viability, p2p, storage) | builder | planned | |
| M3 | L1 impact: DA pre/post aggregation, batch timing | builder | planned | |
| D1 | Recommendations and "other areas to modify" report | orchestrator | planned | |

## Decisions

| Date | Decision | Source |
|---|---|---|
| 2026-12-07 | Devnet runs in both places: local Docker/Podman for functional end-to-end, the perf devbox for scaling and 200ms measurements | owner |
| 2026-12-07 | 2-of-2 accounts follow the Tempo configurable-account model (onchain configuration hash, transaction carries the preimage and owner signatures), alongside a Solidity account that uses the precompiles | owner |
| 2026-12-07 | Seed-ownership recovery proofs use leanVM | owner |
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
| Seed recovery prover, given leanVM has no zero knowledge | (1) Build the recovery transaction on leanVM anyway for one hardened step, documented as unsafe for production until leanVM gains hiding. (2) Move the same circuit to a prover that hides the witness. (3) Drop recovery from the prototype | (1), started after C2 lands. The transaction type and verifier hook are the same either way |

## Early measurements (noisy)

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

## Blockers

| Blocker | Observed | Needs |
|---|---|---|
| Local containers | `podman-machine-default` exists (10 CPU, 14.9 GiB) but is stopped; the active Docker context `podman` is broken (missing metadata). The agent sandbox cannot start it | Owner starts the machine, or approves the agent running `podman machine start` on the host |
| Perf devbox | `ssh brian@192.168.0.106` from the host itself (outside the sandbox) returns `No route to host` | Owner confirms the devbox is up and reachable from this network |

## Cancelled

None.
