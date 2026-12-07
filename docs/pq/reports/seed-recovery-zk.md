# X2B: a witness-hiding proof of seed ownership for recovering a secp256k1 account

The spike's code now lives in this repository: the prover under `etc/tools/pq-recovery-prover` and the verifier in `crates/common/pq-recovery`. Paths such as `risc0/...` refer to the RISC Zero source tree at v3.1.0; `run.log` and `mac-results/` refer to the spike's raw output, which is not committed.

## Recommendation

**Use the RISC Zero 3.1.0 succinct receipt** (a FRI STARK over the recursion circuit, Poseidon2), never its composite or Groth16 receipts. It is the only surveyed zkVM whose hiding is implemented and documented; the zero-knowledge property is unproven and RISC Zero's advisory saying so is open. 3.1.0 is the minimum (GHSA-g6qg-9j8p-7j87 yanked older releases).

Measured on two machines, both on the CPU prover. Mac: Apple M4 Max, 14 cores. Devbox: AMD Ryzen AI Max+ 395, 32 threads, Linux. Neither machine was idle, so every timing is **noisy**; the 1-minute load average is given for each.

| `hash_id = 1` (BIP-32 test vector 1, `m/0'/1/2'/2/1000000000`) | Mac | devbox |
|---|---|---|
| cycles | 937,874 user cycles, 1 segment of 2^20 | same |
| proving wall time | 156 s (load 51), 189 s (load 211) | **51.7 s** (load 10.9), 54.8 s (load not recorded) |
| of which compression to succinct | 15–18 s | 4.6–6.1 s |
| peak RSS | 4.0–5.1 GiB | 9.4 GiB |
| succinct proof | **223,046 bytes** (seal 222,668) | same |
| native verification, 20 runs, 1 thread | 13.2 ms median (11.4–16.0), unpinned, load ~150 | **15.5 ms** median (12.3–17.7), pinned to one core, load 24.6 |
| verifier dependency tree | 141 crates (counted differently; superseded) | 128 crates (132 with build deps), all permissive |

`hash_id = 2` (BIP-39 development mnemonic at `m/44'/60'/0'/0/0`) takes **63,664,409 cycles in 65 segments**: an estimated **55 minutes** on the devbox (linear in padded cycles; the plain-guest proof's 60 s per segment agrees) and 2.5–3 hours on the Mac. **Not run**: the devbox is committed to other work.

## Evidence for hiding

**Read (docs).** "The RISC Zero zkVM hides all program inputs and all witness data, and targets perfect zero-knowledge. Nevertheless, we have not written a mathematical argument…" (`website/api/security-model.md:33-37`, v3.1.0); un-recursed proofs leak execution length (`:46-49`). Advisory GHSA-5xgj-pmjj-gw49 (2024-07, "all versions", unpatched) cites Haböck–Kindi (eprint 2024/1037): not provably zero knowledge. v1.1.0 "increas[ed] the amount of noise" per that paper (`CHANGELOG.md:115-121`).

**Read (source, v3.1.0).**
- The recursion circuit writes `ZK_CYCLES = 1024` rows of uniform random elements from `rand::rng()` into its data and accumulator columns (`risc0/circuit/recursion/src/prove/witgen.rs:101-121,147-166`; `risc0/zkp/src/lib.rs:42`), and every group is evaluated on the coset `3·D` (`risc0/zkp/src/prove/prover.rs:38-48`, `poly_group.rs:47-54`).
- **No random padding found in the rv32im (segment) prover**: only `rand_z`, a checksum point (`prove/hal/mod.rs:129-141`). Treat segment and composite receipts as not hiding; inside a succinct receipt they are recursion witness.
- Halting zeroes the post-state memory root (`zkvm/src/claim/receipt.rs:165-170`).

**Ran.** Two proofs of one statement and witness differ in 220,095 of 223,046 bytes on the Mac and 220,219 on the devbox. In both cases the first difference is at offset 1,160, after the seal length and public header. That is **necessary, not sufficient**.

**Inferred.** The succinct receipt hides under RISC Zero's unproven design argument; my verifier accepts only succinct receipts with `hashfn == "poseidon2"`.

## Survey

The middle column asks: does the proof hide the witness before any elliptic-curve wrap?

| System (version read) | PQ hash-based proof | Hides witness before any EC wrap? | Evidence | Maintenance |
|---|---|---|---|---|
| RISC Zero 3.1.0, succinct | yes, FRI/Poseidon2 | **yes, implemented and documented as a target, unproven** | above | risc0 active (3.1.0 in Nov 2026; last push 2026-12-03). **Boundless is retired**: "ZK proving operations are paused indefinitely" (boundless README), and the GitHub repo is archived. That is the proving market, not the zkVM. |
| RISC Zero, composite | yes | no randomness found | above | — |
| SP1 Hypercube (repo main, Dec 2026) | yes (multilinear) | **no / not documented** | The STARK prover has no masking. VEIL, a ZK wrapper, is "experimental, proof-of-concept… not audited" (`slop/crates/veil/README.md:3`), and no prover crate depends on it (grep). | active |
| OpenVM 2 (main, Nov 2026) | yes, SWIRL + WHIR | **no / not documented** | see the paragraph below | active |
| ZisK (main, Dec 2026) | yes, PIL2 FRI | **not documented** | The only blinding in pil2-proofman is in pilfflonk, the KZG final SNARK (`setup/pilfflonk/src/layout.rs:8-12`). | active |
| Airbender (main, Nov 2026) | yes, M31 FRI | **not documented** | No RNG in the `prover/src` code; the only `rand` use is commented out (`merkle_trees/blake2s_for_everything_tree.rs:263`). "Masking" there refers to the lookup argument. | active |
| Pico (main, Nov 2026) | yes | **not documented** | No hiding or blinding in the docs or the prover source (grep). | active |
| Jolt (main, Dec 2026) | ZK path is **not** hash-based | ZK only with Dory (BN254 pairings) via BlindFold. The lattice backend, Akita, has no ZK (`book/src/how/blindfold.md:3`, `appendix/pcs.md:24-33`). | — | active |
| Stwo (main, Dec 2026) | yes, Circle STARK | **not documented** | nothing in the README or the prover | active |
| Plonky3 uni-stark + `HidingFriPcs` | yes | **yes, documented and enforced** | Hiding requires both commitments to be hiding. It enforces a mask budget `N ≥ 2(queries + D·points)` per Haböck–Kindi §4.2 (`fri/src/hiding_pcs.rs:93-140`). Random trace extension is in `uni-stark/src/prover.rs:225-231`, which notes "only statistically zk" (`:358-366`). It is a toolkit, not a VM. | active |
| leanVM | yes, WHIR | no | previous spike | — |

**OpenVM 2.** Its security model describes SWIRL with WHIR over BabyBear and states soundness assumptions only, no hiding (`docs/vocs/.../security/security-model.mdx:10-30`). In `openvm-stark-backend`, `rand` appears only in test modules (e.g. `crates/stark-backend/src/prover/poly.rs:750-758`, under `#[cfg(test)]`): the prover is deterministic. A recovery proof on OpenVM 2 would publish WHIR in-domain openings (linear combinations of register and memory columns holding the seed), out-of-domain evaluations and sumcheck messages, all deterministic functions of the witness, as with leanVM. It guarantees nothing about the seed, and two proofs of one witness are identical, hence linkable. I built no extraction attack.

**If not RISC Zero:** a purpose-built circuit on Plonky3's hiding FRI: a SHA-512 compression AIR (~4,110 instances for `hash_id = 2`), HMAC/PBKDF2 chaining, non-native secp256k1 scalar multiplication (the hard part), mod-n checks and Keccak (p3 has an AIR). Folding needs a hiding recursive verifier, which Plonky3 does not ship. Inferred size: 2–4 engineer-months plus audit, 1–3 more for aggregation.

## Statement, layout and the seed argument

**Public values: 61 bytes, committed raw as the journal.**

| bytes | field | encoding |
|---|---|---|
| `[0, 20)` | `account` | 20 raw bytes |
| `[20, 52)` | `new_owner` | 32 raw bytes |
| `[52, 60)` | `chain_id` | big-endian `u64` |
| `60` | `hash_id` | `1` or `2` |

The guest panics, so no proof exists, on: `IL ≥ n` or a zero key at any level, a seed outside 16–64 bytes, a path over 10 indices, a secret kind not matching `hash_id`, or an address mismatch. Mnemonics must be passed NFKD-normalised.

**I agree with the seed reasoning.** An exported `m/44'/60'/0'` xpub becomes, post-quantum, an xprv witnessing every address below it. The seed sits behind HMAC-SHA512, so even a leaked master key (depth 0) does not yield it. Raw-key accounts, brainwallets and wallets that exported their seed stay unrecoverable.

## Measurements

**Machines and toolchain.** Mac: Apple M4 Max, 36 GB RAM, macOS. Devbox: AMD Ryzen AI Max+ 395, 32 threads, Arch Linux kernel 7.2.14, with `RAYON_NUM_THREADS=32`. On both, the host was built with rustc 1.96.0 and the guests with the risc0 rustc 1.91.1, without Docker, from untracked source. **The image IDs differ between the two machines**, which confirms that local builds are not reproducible across hosts:

| guest | Mac | devbox |
|---|---|---|
| precompile | `d1c0decf…b8ed0894` | `6c3979b9…0d0c6645` |
| plain | `fd578efd…ddab2d48` | `a5bf403d…37bb301d` |
| aggregator | `8d48d8ce…14ba3bfd` | `33f7cfe0…4dc9bbb3` |

**Devbox history.** The first attempt (12:42 PST) was stopped by the orchestrator at 13:10 for load tests, mid-proof. The completed run ran 13:45–14:12 PST, exit 0, alongside a Docker devnet (three L2 nodes plus an L1), the live mainnet node, another benchmark for part of the run, and a workspace compile from about 14:07. The load gate (≤ 3) gave up after five 30 s retries before every timed stage.

| run | machine | user cycles | segments (2^20) | prove | peak RSS | proof bytes | load (1 min) |
|---|---|---|---|---|---|---|---|
| `hash_id=1`, precompiles | Mac | 937,874 | 1 | 189 s / 156 s | 4.0 / 5.1 GiB | 223,046 succinct; 281,458 composite (not hiding) | 211 / 51 |
| `hash_id=1`, precompiles | devbox | 937,874 | 1 | 51.7 s / 54.8 s (composite 47.1 / 48.7, compress 4.6 / 6.1) | 9.4 GiB | 223,046; composite 281,458 | 10.9 / not recorded |
| `hash_id=1`, Metal build | Mac | 937,874 | 1 | 251 s | 3.2 GiB | 223,046 | 162 |
| `hash_id=1`, no precompiles | devbox | 13,876,405 | 14 | **843.7 s** (composite 675.3, compress 168.4) | 9.4 GiB | 223,046; composite 3,938,917 | 12.5, noisy |
| `hash_id=2`, precompiles | both | 63,664,409 | 65 | **not run**; estimated 55 min on the devbox, 2.5–3 h on the Mac | — | — | — |
| `hash_id=2`, no precompiles | both | 72,777,420 | 74 | not run | — | — | — |
| aggregate of 2 succinct receipts | Mac | 32,152 | — | 59 s | 1.5 GiB | 223,046; verifies in 14.8 ms | 47 |

The Metal build gave no speedup (same user CPU time); GPU use unconfirmed.

**Precompiles.** Only secp256k1, via the bigint precompile (`k256/v0.13.4-risczero.1`, `crypto-bigint v0.5.5-risczero.0`; the fork needs k256's `ecdsa` feature). There is no SHA-512 precompile, so SHA-512/HMAC/PBKDF2 run as RV32IM code (~15,500 cycles per compression); Keccak is software. Without precompiles `hash_id = 1` costs 14.8× the cycles, `hash_id = 2` only 1.14×.

**Tests (all pass on both machines).** Core unit tests (Mac) cover every level of BIP-32 vector 1 and the development key (`0xf39F…2266`). On both machines, the verifier rejects a changed `account`, `new_owner`, `chain_id` or `hash_id`, a flipped seal bit, a truncated proof and an unknown proof-system byte, and a wrong seed, wrong path or other account fails to prove (`AddressMismatch`). **Different program (devbox):** the plain-guest proof is rejected under the precompile image ID (claim digest mismatch) and accepted under its own ID. The mnemonic tamper test was not run, because it needs the `hash_id = 2` proof.

## Node interface, browser and folding

**What a node links.** The verifier crate `seedproof-verifier` is prover-agnostic:

```rust
verify_recovery(system: u8, program_id: &[u8; 32], public: &PublicValues, proof: &[u8])
```

`system = 1` is RISC Zero 3.1 succinct and `program_id` is the image ID. Consensus must pin the allowed `(system, program_id)` pairs, and implicitly RISC Zero's control root through the `risc0-zkvm` version. Upgrading risc0 or rebuilding the guest changes them and invalidates old proofs (3.1.0 did), so changes need a fork. Pin only IDs from a reproducible Docker build (`cargo risczero build`): the Mac and devbox IDs above already differ. On the devbox, the verifier's tree is 128 crates under `cargo tree -e normal` (132 with build dependencies), all MIT, Apache-2.0, BSD, Zlib, Unlicense or CC0. The node links `risc0-zkvm` (`default-features = false`, `std`, `disable-dev-mode`) and `borsh`. That includes the unused `risc0-groth16`, 14 arkworks crates, and the rv32im and keccak circuit crates.

**Browser: no.** The verifier builds for `wasm32-unknown-unknown` (ran on both machines). The prover does not. On the Mac it failed on `getrandom`, then on the `nvtx` C build script. On the devbox it failed on `nvtx` too: `unistd.h` was not found. It also needs four C++ `*-sys` crates and threads. Peak memory was 4–5 GiB on the Mac and 9.4 GiB on the devbox at 32 threads, at or above wasm32's 4 GiB cap (inferred). Smallest helper: the native `seedproof` binary as a `127.0.0.1` service (random port, one-time token, CORS for the playground origin only). The seed never leaves the machine.

**Folding: supported** (ran on the Mac with 2 receipts; the devbox aggregation was not run). `methods/agg` calls `env::verify` per user and the recursion `resolve` program discharges each check. The folder sees only succinct receipts and public values, never `x`.

## Not run and unverified

- **Not run:** devbox round 2 (the `hash_id = 2` proof, an estimated 55 minutes of devbox CPU, plus its tamper test and devbox aggregation). The devbox is committed to other work today, and the Mac would take 2.5–3 hours. The `hash_id = 2` cost is therefore only extrapolated from cycle counts.
- RISC Zero's zero knowledge is unproven, and the Haböck–Kindi advisory is open.
- Whether the Metal build used the GPU is unconfirmed.
- All timings are noisy. On the devbox the load average never fell to the gate of 3: proofs ran at 10.9–12.5, verification at 24.6, and the repeat proof's load was not recorded. On the Mac, load was 47–211 and verification was unpinned.
- The survey rows other than RISC Zero and Plonky3 rest on docs and grep, not deep reading.
- Untrusted borsh input sizes are not capped before decoding.
