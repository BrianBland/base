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
| X1c | Off-path aggregation service `base-pq-aggregator`: follows a chain, proves each window of leanSPHINCS signatures, reports lag and byte savings | builder (GPT Sol 6.2) | complete | `9896302028`. Own workspace (leanVM needs a newer Rust). Run against real devnet blocks and in `follow` mode on the live devnet ([MEASUREMENTS.md](MEASUREMENTS.md) section 7) |
| X1 | Signature segregation in consensus (signatures out of the transaction hash, sidecar in gossip, proof in the L1 batch) | none | not started | Design in SPEC section 8.1. Touches transaction encoding, the pool, the engine API, gossip, the batcher and derivation; not attempted in this prototype |
| X2a | Spike: leanVM proof of BIP-32 derivation (SHA-512 in zkDSL, Schnorr link, zero-knowledge check) | builder (Opus 5.5) | complete | [Report](reports/seed-recovery-spike.md). The circuit works and is cheap; leanVM does not hide the witness. Owner decision needed, see Open decisions |
| X2b | Choose a witness-hiding, hash-based prover for seed ownership and prove the BIP-32 statement end to end | builder (Opus 5.5) | complete | [Report](reports/seed-recovery-zk.md). Devbox run: 51.7 s and 54.8 s to prove on 32 threads. RISC Zero 3.1.0 succinct receipt: hiding is implemented and documented as a target but **unproven**, with an open upstream advisory. None of SP1, OpenVM 2, ZisK, Airbender, Pico or Stwo documents hiding before an elliptic-curve wrap. Seed-to-address proof: 938 k cycles, 223 KB, verifies in 13 ms; proving took about 3 minutes on the loaded Mac. Mnemonic proof: 63.7 M cycles, estimated 2.5 to 3 hours on the Mac, not run. The prover does not build for the browser |
| X2 | secp256k1 account recovery transaction verified by the node (authenticator `0x…aa04`, one-time, retires the secp256k1 key) | builder (Opus 5.5) | works on the devnet, lesser findings open | `35b989a140`, fixes `b3ecdb72a5`. First review: 4 P0 (proof not bound to the transaction; crash on a malformed proof; old-key authority through deposits and delegation; validity depending on a build flag) and 5 P1. Second review: all P0 resolved, 6 lesser findings open (proof-byte malleability, estimation and payer-RPC code check, some checks after verification, a pool race, predicates in the default mode, two weak tests). [Devnet run](reports/devnet-recovery.md): recovered from the playground, old key rejected, batch derived from L1 |
| X3 | Add SLH-DSA-SHA2-128s, SHRINCS and P-521 as schemes for transactions, account owners and precompiles | builder (Opus 5.5) | complete except SHRINCS; reviewed | `9ed9b3ea5e`: SLH-DSA-SHA2-128s (`0x…0203`, 103,000 gas) and P-521 (`0x…0205`, 101,000 gas; classical). SHRINCS cancelled: neither Rust implementation matches the specification's vectors (one fails all five stateful vectors, the other implements a different spec); `0x…0204` reserved. Gas measured on a loaded Mac. Review: P-521 accepted a forbidden compact key encoding (fixed `2c5b6df611`); SLH-DSA worst-case verification cost not measured, price may be low. Runs on the devnet |
| X2C | Spike: can the recovery proof be generated in a browser, and can it be smaller | builder (GPT Sol 6.2) | complete | [Report](reports/wasm-prover-feasibility.md). Plonky3 with hiding runs in WebAssembly; stand-in circuits only. Smallest 100-bit proof 253 KB |
| T2 | Every scheme and configurable M-of-N accounts in the playground, CLI and end-to-end runner | builder (Opus 5.5) | complete | `4a0d331ba1`, Send-tab gas fix `4548be9e17`. [Devnet run](reports/devnet-e2e-all-schemes.md): 63 of 63 runner steps, including 2-of-3 across three schemes and a weighted account; 69 of 69 with the key registry at `fd2643507e`. Playground Send and M-of-N tabs driven in headless Chrome at `58d4766f47` |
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
| E1 | Full devnet run exercising every feature | orchestrator | complete | secp256k1, Falcon-512 and leanSPHINCS sequencers; PQ system addresses; every scheme, M-of-N accounts and the key registry ([69 of 69 runner steps](reports/devnet-e2e-all-schemes.md) at `fd2643507e`); playground in a browser; [account recovery](reports/devnet-recovery.md) |
| M1 | Per-operation measurements and suggested gas prices | orchestrator | complete | [MEASUREMENTS.md](MEASUREMENTS.md). Adopted in code: Falcon-512 3,000, leanSPHINCS 17,000, SLH-DSA-SHA2-128s 175,000, P-521 40,000 |
| M2 | Scaling impact vs classical (block building, 200ms viability, p2p, storage) | orchestrator | complete | Load matrix with and without the batcher's data throttle, under Falcon-512 and leanSPHINCS sequencers. [MEASUREMENTS.md](MEASUREMENTS.md) sections 5, 6 and 9 |
| M3 | L1 impact: DA pre/post aggregation, batch timing | orchestrator | complete | [MEASUREMENTS.md](MEASUREMENTS.md) section 4, [REPORT.md](REPORT.md) section 4. Post-aggregation figures are computed, not run |
| D1 | Recommendations and "other areas to modify" report | orchestrator | complete | [REPORT.md](REPORT.md), covering account recovery, every scheme, the key registry and the open review findings |

## Phase 4: fast hash-based signing, PQ p2p, tripwire, and doc cleanup

| ID | Task | Owner | Status | Notes |
|---|---|---|---|---|
| P4-C | Two-pass design council (`council-architect` + `council-skeptic`) on fast hash-based signing, PQ P2P, and `secp256k1` tripwire | orchestrator | complete | Specified in [SPEC.md](SPEC.md) (`0648038f5c`, refined in `04c5903275`): §7.1 `EpochXmss`, §7.2 `/base/pq-transport/1`, §8.3 `PqSecp256k1Tripwire` |
| P4-1 | `EpochXmss` block signing (`0x10` on `v5`): 1,024-leaf SHA-256 WOTS+ tree certified once per epoch by Falcon-512, leanSPHINCS or SLH-DSA-SHA2-128s | builder (Opus 5.5) | complete | `ad3c42dccf`, review fixes `03762a02a7`; cross-family re-review (`GPT-6.2 Astra`): `PASS` (`OK with notes`). Devbox Criterion: **46.4 µs** sign, **55.4 µs** cached verify, 89 ms background tree build |
| P4-2 | PQ `libp2p` / `discv5` transport `/base/pq-transport/1` (`X25519 + ML-KEM-768` + pluggable `PqPeerIdentity` + 33-byte `"pq"` ENR locator) | builder (Opus 5.5) | complete | `5c0e0ea412`, review fixes `2b572f0204` and `02bb20efbf`. IPv4 ENR 194 B / IPv6 209 B (`<= 300 B`); `ML-KEM-768` ~11 µs on devbox |
| P4-3 | Optional `secp256k1` and `ECRECOVER` tripwire (`PqSecp256k1Tripwire` schedule + irreversible `ActivationRegistry` latch + `base-pq tripwire`) | builder (Opus 5.5) | complete | `feb06389e8`, review fixes `6f890f88fc` (`.stateful()` `0x01` against cross-block cache split) and `77e43a9f1c` (`eth_call` simulation fix) |
| P4-4 | Markdown cleanup: single current table per topic in `MEASUREMENTS.md`, `REPORT.md` and `TASKS.md`, plus path scrubbing of raw logs | builder (Opus 5.5) | complete | `1e7fc6a56b`; superseded revision tables and interim scratch notes removed |
| P4-5 | Benchmark `leanXMSS` vs. `leanSPHINCS` leaf aggregation and `2→1`..`16→1` recursion on the 32-core devbox; survey PQ schemes, `pq-devnet-2` and Commonware P2P | orchestrator | complete | `leanXMSS` reaches **7,536 sigs/s** (6.2× less RAM); `16→1` folds 65,536 `leanXMSS` in `0.823 s` and 16,384 `leanSPHINCS` in `0.482 s` ([MEASUREMENTS.md §7](MEASUREMENTS.md#7-signature-aggregation-leansphincs-leanxmss-and-k-ary-recursion), [REPORT.md §2](REPORT.md#2-recommendations)) |
| P4-6 | Full Phase 4 devnet run (`leanSPHINCS` `EpochXmss` sequencer + required `/base/pq-transport/1` `leanSPHINCS` P2P + PQ system roles + 69-step `e2e` + live `tripwire`), docs, teardown | orchestrator | complete | [Report](reports/devnet-e2e-phase4.md): 69/69 `e2e` steps + 9/9 `tripwire` checks at `939646d3b9`, builder and follower synced at block 245 post-tripwire; devnet down and `perf lock` released |
| P4-7 | Benchmark `ML-DSA-44/65/87` (`aws-lc-rs` vs. `fips204`) and `SLH-DSA-128f/128s` (`SHA2` vs. `SHAKE`) on devbox and Mac | orchestrator | complete | `ML-DSA-44` (`aws-lc-rs`): `58 µs` sign, `21.2 µs` verify (`3,000` gas `ECRECOVER` parity); `SLH-DSA-SHA2-128f`: `9.23 ms` sign, `533 µs` verify (`~490k` wc gas, `17,088 B` sig) ([MEASUREMENTS.md §1](MEASUREMENTS.md#1-signature-schemes)) |
| P4-8 | Signature crate matrix: every Rust implementation of SLH-DSA, ML-DSA, Falcon-512 and leanSPHINCS (incl. `slh-dsa` 0.2, `mach205`, `libcrux-ml-dsa`, `pqcrypto-*`, liboqs) across default / `target-cpu=native` / `asm` builds on devbox and Mac, with cross-implementation interop checks | orchestrator | complete | [MEASUREMENTS.md §1](MEASUREMENTS.md#implementation-matrix): `slh-dsa` 0.2 is 1.77× faster than `fips205` (byte-identical output); `mach205` 2.5× single-thread, 1.0–1.5 ms with Metal GPU; `target-cpu=native` slows SLH-DSA on Zen 5 |
| P4-9 | Re-measure `mach205` `ada2cd4`; switch Base SLH-DSA to `slh-dsa` 0.2; add opt-in `mach205` signing and an SLH-DSA load workload; sweep SLH-DSA load on the devnet | orchestrator, builder (Opus 5.5) | complete | `651c902323`; [devnet load runs](reports/devnet-load-runs.md#slh-dsa-sha2-128s-signed-with-mach205-651c902323): 769 TPS of SLH-DSA transfers, limited by the load generator's signing (760–840 tx/s); 22.0 ms sign / 33.8 µs verify single-threaded on the devbox |
| P4-10 | ML-DSA-44/65/87, SLH-DSA-SHA2-128f, SLH-DSA-SHAKE-128s/f and FAEST-128s/f as Base schemes (`0x06` to `0x0d`, precompiles `0x…0206` to `0x…020d`), direct ML-DSA/SLH-DSA block signing | builder (Opus 5.5) | complete | `a2e10ec63c`; NIST ACVP vectors (ML-DSA), KATs (FAEST) |
| P4-11 | Load workloads and L1-data rows for the new schemes; tripwire admin accepts every PQ scheme | builder (Opus 5.5), orchestrator | complete | `ad4ab6d97c` |
| P4-12 | Fast SLH-DSA block and P2P handshake signing with a pooled `mach205` signer (`--p2p.pq-sign-threads`, `--p2p.pq-identity-epoch`) | builder (Opus 5.5) | complete | `6e63b91c20`, merged in `1cfb257e36` |
| P4-13 | Reprice every PQ precompile from devbox + Mac benchmarks | orchestrator | complete | `cd53c8d075` (SLH-DSA-SHA2-128s 175,000 → 30,000) |
| P4-14 | Devnet campaign: e2e with an SLH-DSA sequencer and P2P (117/117), nine sequencer keys, load sweeps for every new scheme; consolidate `MEASUREMENTS.md`/`REPORT.md` into per-topic tables | orchestrator | complete | [reports/devnet-load-runs.md](reports/devnet-load-runs.md), [reports/devnet-e2e-nist-schemes.md](reports/devnet-e2e-nist-schemes.md) |
| P4-15 | Commonware PQ crates (monorepo `4c4c75f`) for `/base/pq-transport/2` (ML-KEM-768, namespaced ML-DSA/FN-DSA/SLH-DSA identities) and FAEST v3; reprice FAEST; devnet rerun (117/117 e2e, propagation, FAEST load) | builder (Opus 5.5) + orchestrator | complete | `b3563d0131`, `50a071e371` (FAEST 2,273,000 → 370,000, 599,000 → 57,000 gas) |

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
| 2026-12-07 | Asked: register Falcon keys once; prove in the browser; smaller recovery proofs. Answered in REPORT section 2; key registry built in C8 | owner |
| 2026-12-07 | PQ features activate with the existing genesis-only `Zenith` gate (`just devnet up zenith`) instead of a new upgrade | orchestrator |
| 2026-12-07 | Falcon uses `fn-dsa` 0.4 (Pornin); leanSPHINCS uses `lean_sphincs` from leanVM pinned at `b813e679` | orchestrator |
| 2026-12-07 | Devnet L2 owner and activation admin: a single-key leanSPHINCS address, to move to a 2-of-2 configurable account; they sign rarely and leanSPHINCS rests on hash security alone | orchestrator |
| 2026-12-07 | Write the PQ unsafe block signer address into the L1 `SystemConfig` genesis value (a 20-byte devnet genesis value, not an L1 contract change) | orchestrator |
| 2026-12-07 | Accept that PQ-owned roles cannot act before Zenith (block 100 in `zenith` mode) on the devnet | orchestrator |
| 2026-12-07 | Fund PQ accounts in addition to the Anvil accounts, so existing tests and tools keep working | orchestrator |
| 2026-12-07 | Leave the validity-predicate sidecar secp256k1-only and document it | orchestrator |
| 2026-12-08 | Fast hash-based block and P2P signing uses disposable in-memory `EpochXmss` trees certified by the stateless root key (zero disk state, no leaf-counter persistence hazard) | council, orchestrator |
| 2026-12-08 | Consensus P2P uses `/base/pq-transport/1` (`Noise_XX_25519 + ML-KEM-768` + `PqPeerIdentity`) + 33 B `"pq"` ENR commitment for the prototype, with a recommended production migration to Commonware behind `GossipTransport` (~10k net LoC reduction) and `ERC-8517`/`ERC-8519` key derivation | owner, council, orchestrator |
| 2026-12-08 | `secp256k1` tripwire evaluates `scheduled || parent_state.latch` once per block at block start (so `activate` in `N` takes effect at `N+1`), registers `0x01` `.stateful()` under Zenith, and keeps `0x…aa04` recovery open | council, orchestrator |
| 2026-12-17 | Adopt Commonware's unreleased PQ crates only where Base defines the signed message (P2P identities, FAEST); keep FIPS crates for transactions and precompiles because Commonware signs only `union_unique(namespace, msg)`; keep `mach205` as the SLH-DSA signer | owner |

## Closed out

The devnet was taken down (`just --justfile etc/docker/Justfile down`) and the devbox's experiment lock released (`unlocked`) after the Phase 4 full-stack devnet and tripwire run (`939646d3b9`). Nothing of this work is running on the devbox or on the Mac: no devnet containers, tunnels, playground server or headless browser. The mainnet node, L1 clients and other containers on the devbox (`base`, `lighthouse`, `reth`, `homeassistant`) were not touched.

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
