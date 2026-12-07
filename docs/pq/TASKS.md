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
| S1 | Design spec `docs/pq/SPEC.md` (wire formats, addresses, gas, activation) | orchestrator | running | |
| C1 | `base-common-pq` crate: leanSPHINCS + Falcon-512 keygen/sign/verify, address derivation, benches vs k1 | builder (Opus 5.5) | running | |
| C2 | Base transaction PQ authenticators (sender and payer), intrinsic gas, txpool, builder, RPC | builder | planned | needs C1, S1 |
| C3 | PQ verify precompiles (leanSPHINCS, Falcon-512) with measured gas | builder | planned | needs C1 |
| C4 | PQ unsafe block signer: gossip envelope, sequencer signing, validation | builder | planned | needs C1, S1 |
| C5 | System address audit and PQ-safe devnet config | builder | planned | needs R4 |
| C6 | 2-of-2 (k1 + PQ) smart account using the precompiles | builder | planned | needs C3 |
| C7 | Client tooling: PQ wallet CLI and load-test PQ signers | builder | planned | needs C2 |

## Phase 2: stretch

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| X1a | Measure leanVM leanSPHINCS aggregation (time, memory, proof size, threads) | builder (GPT Sol 6.2) | running | decides same-block vs B+n |
| X1 | leanVM STARK aggregation of leanSPHINCS Base transaction signatures in blocks | builder | planned | needs X1a, C2 |
| X2a | Spike: leanVM proof of BIP-32 derivation (SHA-512 in zkDSL, Schnorr link, zero-knowledge check) | builder (Opus 5.5) | running | leanVM has no SHA-512 or secp256k1 and is not zero knowledge |
| X2 | secp256k1 EOA recovery transaction with STARK proof of seed phrase ownership | builder | planned | needs X2a |

## Phase 3: devnet, measurement, docs

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| E1 | Full devnet run exercising every feature | builder | planned | blocked on devnet runtime (Q1) |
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

## Cancelled

None.
