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
| C5 | System address audit and PQ-safe devnet config | builder | planned | needs R4 |
| C6 | Configurable accounts (Tempo model): config-hash precompile `0x8130…aa03`, multi-owner auth, `updateConfig` | builder | planned | needs C2. Spec section 4 |
| C7 | Client tooling: PQ wallet CLI and load-test PQ signers | builder | planned | needs C2 |

## Phase 2: stretch

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| X1a | Measure leanVM leanSPHINCS aggregation (time, memory, proof size, threads) | builder (GPT Sol 6.2) | running | decides same-block vs B+n |
| X1 | leanVM STARK aggregation of leanSPHINCS Base transaction signatures in blocks | builder | planned | needs X1a, C2 |
| X2a | Spike: leanVM proof of BIP-32 derivation (SHA-512 in zkDSL, Schnorr link, zero-knowledge check) | builder (Opus 5.5) | running | Preliminary, from the spike and not yet verified by the orchestrator: leanVM proofs have no hiding, so a seed-ownership proof may leak the secret. Spike continues for cost numbers; report due |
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
