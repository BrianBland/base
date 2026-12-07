# X2 spike: proving seed ownership of a secp256k1 account in leanVM

Measured against leanEthereum/leanVM at `b813e6792f81be77b6b6bef8baae539a0426fe48`, unmodified. The spike code (a `seed_recovery/` crate and its zkDSL guest) lives in a local leanVM clone and is not in this repository yet; paths below such as `seed_recovery/guest/seed_recovery.py` refer to that clone.

## Blocker first: leanVM proofs do not hide the witness

leanVM is not zero knowledge, and that is not a missing proof of something that happens to hold: the protocol has no hiding mechanism at all. In this application the witness holds the parent key `k_par` and chain code `c_par`. Whoever sees a proof (in the mempool, say) gets deterministic, unmasked linear functionals of those secrets and of every intermediate value. If they can recover the secrets, they can front-run the recovery with their own proof for a different `m`, and they can claim every sibling account under the same parent. Until hiding is added, the scheme as specified is **not safe** on leanVM. The proving costs below are useful only if hiding is added later, or if another, hiding proof system is used for the same circuit.

### What a proof provably reveals (cited)

- The spec says so: "though leanVM is not (yet) zk" (`doc/leanvm/body/01-introduction.tex:13`).
- **No prover randomness.** The proof is a deterministic function of (program, public input, witness). In the stable prover sources, `rand` appears only under `#[cfg(test)]` (e.g. `crates/stable_prover/lean_vm_core/src/leaf.rs:422-425`). The `rand` dev-dependencies in `crates/stable_prover/*/Cargo.toml` are for tests. Grinding takes the smallest valid nonce (`AGENTS.md`, "Security and Fiat-Shamir").
- **The committed oracle is a plain Reed-Solomon encoding of the witness.** Commit sends `Enc_0(f(u,·))` for each of the `2^ℓ0 = 64` lanes (`doc/leanvm/body/b-polynomial-commitment-scheme.tex:70`; `INITIAL_FOLDING_FACTOR = 6` at `crates/verifier/src/whir.rs:15`). The witness words are read directly as novel-basis coefficients, with no conversion or masking (`doc/leanvm/body/d-novel-basis.tex:41-45`). Lanes are contiguous blocks of the stacked witness (`crates/stable_prover/pcs/src/whir.rs:103-118`, "the message is whole lane blocks of the stack").
- **Merkle leaves are unsalted.** A leaf is `zeros ‖ row` (`crates/stable_prover/pcs/src/merkle.rs:11`). Each query opens the full 64-symbol row anyway.
- **Opened symbols.** Level 0 opens 218 rows at rate 1/2, or 55 at rate 1/16, for stacked sizes 2^20 to 2^30 (`crates/verifier/src/whir.rs:43-48`). Positions are uniform over the whole domain, 0 included (`whir.rs:95-107`). Each opened symbol is `P_u(x) = Σ_j f(u,j)·X_j(x)`, a public K-linear combination of one lane's words. At `x = 0` it is exactly the lane's first word, because `X_j(0) = 0` for `j > 0` (`d-novel-basis.tex:41`). That event has negligible probability per query. At rate 1/2 that is 218 × 64 = 13,952 K-symbols, about 0.89 Mbit of linear equations in the witness, from level 0 alone.
- **More is sent in clear.** The final WHIR level sends the folded polynomial's coefficients, a random linear combination of the witness (`b-polynomial-commitment-scheme.tex:111`). Also in clear: the later levels' opened rows, the OOD answers `ŷ_i = f̂(z_i)` (`b-…tex:70`), the table-sumcheck column evaluations at a random point, and the bus GKR, Keccak GKR and sumcheck messages. None is masked.

### What is inferred, not shown

The guest's data-path cells are mostly bits, and control flow does not depend on the data, so addresses and pcs are public. A proof therefore gives roughly 1 Mbit of GF(2)-linear equations, plus the AND relations of about 0.66M `MUL` rows, over about 1.7M unknown data cells (stage 3). **I have not shown** that this lets anyone recover `k_par`/`c_par`, and I built no attack. The claim I can stand behind: the protocol gives no hiding guarantee, and it reveals an amount of linear information about the witness of the same order as the witness's size.

A side effect of having no hiding: the Schnorr link (steps 1 and 2) does not keep `k` secret either. Post-quantum, `k` is no secret in any case.

### What adding hiding would take (estimate only, nothing implemented)

- **PCS:** mask each committed lane with random coefficients so that the opened rows and the final polynomial are simulatable (ZK-WHIR/Ligero-style). Salt the Merkle leaves. Use a masked OOD answer.
- **IOP:** zero-knowledge sumchecks (masking polynomials) for the bus GKR (`leaf.rs`, `gkr.rs`), the table sumcheck (`constraints.rs`), the Keccak GKR (`keccak_gkr`) and ring switching. Mask the column evaluation claims, or route them through hidden openings.
- **Where it lands:** both prover trees (`crates/{stable,experimental}_prover/{pcs,lean_vm_core,keccak_gkr}`) and the experimental tiers (`generate.sh`). Also `fiat_shamir_prover`, all three verifiers (`crates/verifier`, the Lean verifier in `formal/Statement/Verifier/`, and the recursive verifier in `guests/lean_ethereum.py`), the soundness statements and proofs in `formal/`, `bindings/`, and a `PROTOCOL_VERSION` bump.
- **Effort:** this is a protocol change across every verifier plus the formal proofs, so weeks to months (estimate). Upstream would have to agree to it.

## Task results

### 1. API (verified)

The public API does **not** expose this. `lean_vm` only offers `setup`, `aggregate` and the signature schemes (`crates/lean_vm/src/lib.rs:27-67`). Custom programs need the internal crates:

1. `zkdsl_compiler::parse_with_replacements(src, &BTreeMap<String,String>)` (`crates/zkdsl_compiler/src/parser.rs:43`), or `parse` (`:32`).
2. `zkdsl_compiler::compile(&ast) -> CompiledProgram` (`crates/zkdsl_compiler/src/lib.rs:50`).
3. `isa::Program::from(compiled)` (`crates/isa/src/program.rs:29`).
4. Prove: `<P as isa::Prover>::prove(&program, &witness, public_input: [E; 2], log_inv_rate)` (`crates/isa/src/prover.rs:24`), with `P = stable_lean_vm_core::StableProver` or `experimental_dispatch::ExperimentalProver`. The stable tree's own entry point is `stable_lean_vm_core::cpu::prove` (`crates/stable_prover/lean_vm_core/src/cpu/mod.rs:132`). The private inputs are the `witness: &[(String, Vec<Vec<E>>)]` hint streams, one entry per `hint_witness` call (`crates/zkdsl_compiler/zkDSL.md:496-498`).
5. Verify: `verifier::verify_execution(program.bytecode(), &Digest::from_halves(pi[0], pi[1]).0, &proof)` (`crates/verifier/src/lib.rs:193`), or `stable_lean_vm_core::cpu::verify` (`cpu/mod.rs:266`).

The public input is exactly **two 128-bit words** (`zkDSL.md:57`). A larger public statement therefore goes in as its keccak digest, which the guest recomputes. Running the guest without proving: `stable_lean_vm_core::cpu::execute` (`cpu/execute.rs:464`).

### 2. Zero knowledge

See the blocker section above. The supervisor chose to continue to tasks 3 to 6 for the cost numbers anyway.

### 3. SHA-512 compression (verified)

- The guest is `seed_recovery/guest/seed_recovery.py`, stage 1. Each 64-bit word is 64 bit cells:
  - XOR is one `XOR`; Ch and Maj cost 3 and 4 instructions per bit.
  - Rotations are free index permutations.
  - Addition mod 2^64 is a ripple-carry chain at 5 instructions per bit, or 2 to 4 when adding the round constant.
- The block is a hint (1,024 bits, each pinned by `b = b*b`). The public input is `keccak(digest)`.
- The digest matches native SHA-512, which passes the FIPS 180-4 "abc" and empty-string vectors. A wrong public input is rejected at execution and at verification.
- One compression costs **306,613 cycles**, or 302,466 per compression in a loop. The digest is checked against native in tests; numbers are in the table below.

### 4. HMAC step: hardened BIP-32 child plus mod-n add (verified)

- Stage 2 computes `IL = HMAC-SHA512(c_par, 0x00‖k_par‖i)[0..32]` in four compressions. It then checks `IL + k_par == k + w·n` as a 257-bit sum, with `k` and `w ∈ {0,1}` hinted, and checks `k < n` by "no carry out of `k + (2^256−n)`". It requires the hardened bit `i[31] = 1`. The public input is `k`.
- The VM accepts BIP-32 test vector 1, `m/0'` (child key `edb2e14f…afea`). It rejects a wrong parent key, a wrong child key and a wrong public input.
- Cost: **1,218,446 cycles**.

### 5. Link: commitment plus multiply-add mod n (verified)

- Stage 3 adds `C = keccak(r‖k‖salt)`. It then checks `e·k + q·(2^256−n) + r == z + q·2^256` with hinted `q` and `z`. The product `e·k` is a 256-row schoolbook multiply at 6 instructions per bit cell per row; `q·(2^256−n)` takes 65 rows, one per set bit.
- The public input is `keccak(C‖e‖z)`. The verifier would check `e < n`, `z < n`, `zG = R + eK` and `e = H(R‖K‖C‖m)` natively; none of that is implemented here (no curve crate).
- Rejects a wrong `z` and a wrong `q`.
- Cost: **1,697,684 cycles**, so steps 1 and 2 add 479,238.

### 6. Extrapolation to full PBKDF2 (estimated)

- **Compressions.** PBKDF2-HMAC-SHA512 with 2,048 iterations and one 64-byte output block takes 2 compressions per iteration once the pad states are computed: 4,096, plus 2 for the pads and 2 if the mnemonic is over 128 bytes. `m` from the seed takes 4, and three hardened steps take 12. That totals about **4,114 compressions**.
- **Cycles.** At 302.5k cycles per compression that is about **1.25 × 10^9 cycles**. The `U_i` XOR accumulation adds about 1M and the link 0.48M.
- **Per-proof limit.** The committed stack is capped at `2^MAX_STACKED_LOG = 2^30` words (`crates/verifier/src/layout.rs:94`). This guest commits about 22.3 words per cycle (measured, 4 to 64 compressions), so at most about **48M cycles, roughly 140 to 155 compressions, per proof**. I did not run a 2^30 proof: the 36 GB machine was shared and heavily loaded. Peak memory at 2^30 is unmeasured.
- **Proof count.** About **28 to 30 segment proofs**. Each would bind its input and output chaining state through salted keccak commitments in its public input. Without recursion that is about 30 × 0.3 MB ≈ **9 MB** of proofs and about 30 × 25 ms ≈ 0.75 s of verification.
- **Proving time.** Measured on a loaded machine: 21 to 27 s for 64 compressions. Linear scaling would give about **7 to 9 min**, but the 16→64 trend is super-linear (2.5 s → 21–27 s), so expect more. This is noisy and unverified at 2^30.
- **Recursion.** Needed for a single proof, but the existing aggregation guest **cannot** recurse over a custom guest. It verifies only proofs of its own bytecode ("sub-proofs **of this same bytecode**", `crates/aggregation/src/lib.rs:4-7, 25-28`), so a custom guest's proofs are not valid children. Two ways forward: add a SHA-512/seed claim type to `guests/lean_ethereum.py`, which is a protocol change touching `formal/`, or write a new recursive verifier guest for this program. I did not measure what either would cost per node.

## Measurements

Machine: Apple silicon, 14 cores, 36 GB, macOS. It was shared with other builds the whole time (load average 19 to 28, recorded per batch), so **all timings are noisy**. Cycles, committed words and proof bytes do not depend on load. Bytecode lengths are padded to a power of two. "Prove" includes execution. "Verify" is `verifier::verify_execution`.

| stage | cycles | bytecode | committed words | rate | proof bytes | prove experimental | prove stable | verify | load |
|---|---|---|---|---|---|---|---|---|---|
| 1 compression | 306,613 | 524,288 | 7,371,760 | 1/2 | 264,192 | 125–164 ms | 157 ms | 16–23 ms | 19–25 |
| 1 | | | | 1/4 | 182,840 | 240 ms | | 26 ms | 24 |
| 1 | | | | 1/16 | 136,168 | 790 ms | | 17 ms | 23 |
| 2 HMAC + mod n | 1,218,446 | 524,288 | 27,540,576 | 1/2 | 291,344 | 364 ms | 517 ms | 17–19 ms | 25 |
| 3 + link | 1,697,684 | 1,048,576 | 34,880,608 | 1/2 | 270,048 | 461–880 ms (4 runs) | 650 ms | 40–63 ms | 22–26 |
| 3 | | | | 1/4 | 195,120 | 804 ms | | 42 ms | 23 |
| 3 | | | | 1/16 | 151,920 | 3.67 s | | 70 ms | 23 |
| 4 chain ×16 | 4,843,620 | 524,288 | 108,446,336 | 1/2 | 313,824 | 2.53 s | | 21 ms | 25 |
| 4 chain ×32 | 9,683,076 | 524,288 | 216,321,280 | 1/2 | 335,360 | 8.12 s | | 25 ms | 25 |
| 4 chain ×64 | 19,361,988 | 524,288 | 432,071,168 | 1/2 | 346,576 | 21.0 s, 27.4 s | | 21–22 ms | 24–26 |

Table mix for stage 3: XOR 1,029,520, MUL 655,489, SET 93, DEREF 12,569, JUMP 11, KECCAK 2. Peak RSS was not captured (`/usr/bin/time -l` printed nothing in the sandbox).

## Problems with the proposed statement

1. **Zero knowledge** (above). It is the blocker.
2. **Without hiding, the Schnorr link buys nothing.** `k` is visible to a quantum attacker already, and leaks from the proof anyway. Stage 2 alone (publish `k`, verifier checks `kG == K` natively) proves the same ownership for 28% fewer cycles. Publishing `k` is safe only if ECDSA for that account is already disabled when the proof is broadcast. With working ZK the link still keeps `k` from classical observers before that point.
3. **On the standard path, the address key is not a hardened child.** On `m/44'/60'/0'/0/0` the last two steps are non-hardened. Step 3 as written (`k` a hardened child of `(k_par, c_par)`) fits the account key `m/44'/60'/0'`, not the address key. The fuller design reveals the account xpub `(K_acct, c_acct)` and checks `/0/0` natively. In that case the VM must also output, or commit to, the chain code `IR = I[32..64]`, and the native check must derive the address key from it. Otherwise the prover picks `c_acct` freely. My guest does not output `IR`.
4. **Edge cases not handled.** No `IL < n` check and no `k ≠ 0` check (BIP-32 skips such indices; honest probability about 2^-127). The `k < n` path where `IL + k_par` lands in `[n, 2^256)` cannot be tested on real inputs, because no such input is findable.

## Recommendation

**(c) Not viable in leanVM as it stands**, because of zero knowledge.

On cost alone: (b), the last hardened step only, is cheap at 1.2 to 1.7M cycles, under 1 s and about 270 to 290 KB, and runs today. (a), the full PBKDF2 statement, needs about 30 proofs or a new recursive guest, and minutes of proving.

If hiding is added to leanVM, (b) is the practical target, extended to output `IR`. Otherwise run the same bit-sliced circuit on a proof system that hides the witness.

## Verified vs estimated

- **Verified by execution, proof and verification:** the SHA-512 compression, the HMAC-SHA512 BIP-32 hardened step (test vector 1), the mod-n add with `k < n`, the keccak commitment, and the multiply-add mod n. Also every cycle count, committed size and proof size in the table.
- **Estimated:** the PBKDF2 compression and cycle totals, the per-proof compression limit and the proof count, the 2^30 proving time and memory, the effort to add hiding, and whether the leaked linear information is enough to recover the secrets.

## Commands

From `seed_recovery/`:

```bash
cargo build --release --target-dir ../target                      # passed
cargo test --release --target-dir ../target                       # 12 passed
cargo clippy --release --all-targets --target-dir ../target -- -D warnings   # passed
cargo fmt                                                          # applied
../target/release/seed_recovery <1|2|3> <experimental|stable> <log_inv_rate>
../target/release/seed_recovery 4 experimental 1 <16|32|64>
```

Not run: a 2^30 proof, the leanVM workspace tests (no leanVM crate changed), x86 checks, and peak-memory measurement.
