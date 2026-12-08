# Can seed ownership be proved in a browser?

Yes: Plonky3 generated and verified hiding STARK proofs in single-threaded WebAssembly under Node using browser-compatible host APIs. For the actual BIP-32 seed statement, an optimized circuit looks plausible for occasional desktop recovery (roughly 4–20 seconds and 0.5–3 GiB of wasm memory on this class of machine), but a straightforward monolithic AIR would likely exceed wasm32’s memory limit. Build and measure the fixed-base secp256k1 and SHA-512 gadgets before promising browser latency or mobile support.

## Measured

| AIR / original rows | Mode | `uptime` load 1/5/15 min | Prove s | Peak RSS / wasm capacity MiB | Proof bytes | Verify ms | Soundness bits: conjectured / proven model |
|---|---|---|---:|---:|---:|---:|---:|
| Fibonacci 2^14 | Native 14 | 19.54 / 19.13 / 31.08 | 0.094 | 81.6 / — | 351,618 | 1.43 | 105 / 96 |
| Fibonacci 2^14 | Native 1 | 19.54 / 19.13 / 31.08 | 0.207 | 81.0 / — | 357,059 | 1.43 | 105 / 96 |
| Fibonacci 2^14 | Node | 19.54 / 19.13 / 31.08 | 0.492 | 154.2 / 75.9 | 354,614 | 5.60 | 105 / 96 |
| Fibonacci 2^16 | Native 14 | 19.02 / 19.03 / 30.97 | 0.318 | 320.9 / — | 456,610 | 1.76 | 103 / 94 |
| Fibonacci 2^16 | Native 1 | 19.02 / 19.03 / 30.97 | 0.799 | 319.2 / — | 468,751 | 1.76 | 103 / 94 |
| Fibonacci 2^16 | Node | 19.02 / 19.03 / 30.97 | 1.926 | 376.5 / 298.6 | 452,443 | 6.46 | 103 / 94 |
| Fibonacci 2^18 | Native 14 | 18.38 / 18.89 / 30.85 | 1.243 | 1,260.5 / — | 572,604 | 2.11 | 101 / 93 |
| Fibonacci 2^18 | Native 1 | 18.38 / 18.89 / 30.85 | 3.336 | 1,258.3 / — | 583,382 | 2.17 | 101 / 93 |
| Fibonacci 2^18 | Node | 18.75 / 18.96 / 30.81 | 8.086 | 1,145.1 / 1,189.1 | 573,919 | 7.26 | 101 / 93 |
| Keccak-f 2^10 | Native 14 | 17.32 / 18.65 / 30.56 | 0.075 | 119.8 / — | 1,340,698 | 8.04 | 107 / 97 |
| Keccak-f 2^10 | Native 1 | 17.32 / 18.65 / 30.56 | 0.251 | 119.3 / — | 1,342,055 | 9.38 | 107 / 97 |
| Keccak-f 2^10 | Node | 17.32 / 18.65 / 30.56 | 1.121 | 221.5 / 118.9 | 1,340,867 | 23.29 | 107 / 97 |
| Keccak-f 2^12 | Native 14 | 17.32 / 18.65 / 30.56 | 0.660 | 414.5 / — | 1,421,269 | 15.25 | 105 / 95 |
| Keccak-f 2^12 | Native 1 | 18.34 / 18.84 / 30.55 | 1.088 | 414.2 / — | 1,415,500 | 8.36 | 105 / 95 |
| Keccak-f 2^12 | Node | 18.34 / 18.84 / 30.55 | 3.745 | 559.2 / 458.8 | 1,415,818 | 16.52 | 105 / 95 |

Apple M4 Max, Rust 1.97 nightly, release, Node 24.22.1. One fresh process per row, shared host; native 1 is one Rayon worker, not affinity-pinned. Timings exclude trace generation and Postcard serialization/deserialization. Linear capacity is not RSS (not all allocated pages need be resident). The 2-column upstream Fibonacci test AIR fits the full sweep; 2,633-column Keccak calibrates wide traces, whose main LDE alone would be ~20.6 GiB at 2^18 rows.

[Plonky3 `0d80373`](https://github.com/Plonky3/Plonky3/tree/0d803737b681774186cd283b1fd2d8e493655c82): `uni-stark/tests/fib_air.rs` hiding pattern, `HidingFriPcs`, salted Merkle commitments at both layers, four field salt elements and four random codewords, BabyBear quartic extension and Keccak commitments/transcript. Hiding doubles the trace degree domain. Used `FriParameters::new_benchmark_zk`: 4× LDE blowup, 100 queries, binary folds to constant, 10-bit batching and 16-bit query grinding, no fold or OOD grinding. `fri/src/config.rs`’s historical FRI-only heuristic gives 216 bits; the table instead uses `uni-stark/src/security.rs` composite models (123-bit field-cardinality input, 128-bit hash collision assumption). These are model outputs for these AIRs, not an audited or post-quantum deployment target. The mask budget is enforced in `fri/src/hiding_pcs.rs` ([Haböck–Kindi §4.2](https://eprint.iacr.org/2024/1037)).

No upstream patches or new toolchain. Bare `wasm32-unknown-unknown` with SIMD128 and Rayon disabled; the host imports Web Crypto for fresh private RNG seeds and a monotonic clock. Native uses OS entropy. The ~1.35 MB wasm module passed serialization roundtrip, wrong-public-value rejection and fresh-commitment checks under Node. Threaded wasm would need shared memory, workers and Rayon pool integration (and browser cross-origin isolation); not tried.

The Fibonacci check binds a public output; the Keccak calibration only checks valid permutation traces, not an account address or ownership. Neither is a hiding audit or a device-memory compatibility test.

## Sizing the fixed BIP-32 path

Rows below are before hiding/LDE. This is the six-HMAC seed case, not the mnemonic/PBKDF2 case.

| Component | Raw rows → padded rows; main columns | Basis |
|---|---|---|
| 24 SHA-512 compressions + HMAC links | ~1,970–2,200 → 2,048–4,096; 1,600–2,300 | [FIPS 180-4](https://doi.org/10.6028/NIST.FIPS.180-4): 80 rounds, plus init/feed-forward and framing. Roll the schedule across rows rather than unrolling as in Plonky3 `sha256-air/src/columns.rs`; 16 schedule + 8 state words already cost 1,536 bit columns. Reuse bits for rotations and four 16-bit limbs for sums; budget scratch for carry, padding, ipad/opad and inner/outer/chaining links. |
| 3 fixed-base secp256k1 multiplications | ~14k–38k → 16k–65k; 220–500 with range lookups | Use authenticated pre-shifted 4-bit generator tables: 64 mixed adds/scalar, no doubling loop. [EFD mixed Jacobian addition](https://www.hyperelliptic.org/EFD/g1p/auto-shortw-jacobian-0.html#addition-madd-2007-bl) costs 7M+4S, ~2,112 products total. With 26 ten-bit limbs, a schoolbook product/reduction checks 51 convolution coefficients; 4–9 coefficients per row gives 6–13 rows/product. Four limb vectors consume 104 columns; budget the rest for carries, point state, range/table lookup witnesses and wiring. Add rows for constant-time selection constraints, modular adds, exceptional cases and affine conversion. These are design estimates, not a gadget. |
| Account Keccak and mod-order arithmetic | ~24 Keccak rows → 256–512; 2,633 columns. Scalar adds/checks: tens of rows at curve-table width | One padded rate block for a 64-byte uncompressed key; Plonky3 Keccak AIR uses one row per round. Pad beyond the hiding mask minimum. Constrain `IL < n`, nonzero keys, compressed parent-key encoding and public address binding. |

Curve dominates rows and the overall upper range; SHA may dominate cells in the smallest design. An ordinary 4-bit double-and-add loop instead adds ~756 doublings at 2M+5S each ([EFD](https://www.hyperelliptic.org/EFD/g1p/auto-shortw-jacobian-0.html#doubling-dbl-2009-l)), pushing the curve alone toward 0.05–0.11M rows before padding; inline bit range checks can add ~1,000 columns for four limb vectors.

## Extrapolation and decision

Using the Node data as a heuristic: Fibonacci gives ~4.7 KB and 30 µs per row of fixed overhead; wide Keccak adds roughly 43 bytes and 0.34 µs per trace cell. Apply these to the padded tables above, allowing headroom for wiring/lookups: **4–20 s, 0.5–3 GiB** on M4-class desktop assuming similar quotient degrees and separate-width tables connected with sound, hiding lookups. This is not a browser benchmark. Putting SHA width on every curve row, or using doubling plus inline range checks, can require well over 4 GiB and tens of seconds or longer even if memory were available.

At the same benchmark settings, expect **roughly 2–4 MB and 20–70 ms native verification** before aggregation: opened row widths plus one set of FRI/Merkle paths per component, scaled from the Keccak and Fibonacci rows. Lookup columns, higher degree or a stronger security target can move all of these estimates. One run per configuration on a loaded host is not a latency distribution. Build the range-checked fixed-base gadget and benchmark its actual width, then the SHA schedule and linkage; prove the public statement is fully bound and audit hiding, parameter choices, exceptional cases and verifier input limits. A joint hiding multi-table proof is not three independent proofs; aggregation would need a separately engineered recursive verifier and audit (not supplied by this spike).

**RISC Zero in wasm:** Not a near-term alternative: [earlier builds](seed-recovery-zk.md#node-interface-browser-and-folding) hit `getrandom`, then `nvtx` C headers, with C++ kernels and threads still to port. Cutting a 2^20 segment by 2–4× might make its variable buffers fit below 4 GiB, but 4–5 GiB measured native RSS includes other allocations; more segments also add recursion overhead, and neither fit nor speed is demonstrated.

**WebGPU:** A plausible optimization for FFTs and batched hashing after profiling, not a way to compile the existing prover unchanged. WGSL’s limited integer arithmetic, separate GPU buffers/transfers, device limits and a CPU fallback make it a substantial port; it does not remove the circuit or hiding work.

## How small can the proof be?

**Measured:** 2¹⁶ Fibonacci rows, same hiding, field and hash, native release with 14 workers. For each setting, selected the fewest queries reaching **100 bits** in [Plonky3’s proven round-by-round soundness model](https://github.com/Plonky3/Plonky3/blob/0d803737b681774186cd283b1fd2d8e493655c82/uni-stark/src/security.rs) ([theorems](https://eprint.iacr.org/2024/1553)); the conjectured column uses its random-words model. Neither is an end-to-end or quantum-security claim. Medians of three fresh runs; load triples are 1/5/15 minutes.

| Blowup | Queries | Grinding bits batch/fold/query | Max arity/final coefficients/cap height | Proof bytes | Prove ms | Verify ms | Bits proven/conjectured | Load triples |
|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 4× | 148 | 18/0/0 | 2/1/0 | 635,747 | 275.9 | 2.511 | 100/103 | 20.76/17.18/21.23; 20.06/17.09/21.17 |
| 2× | 241 | 18/0/0 | 2/1/0 | 836,910 | 177.4 | 3.491 | 100/103 | 20.06/17.09/21.17 |
| 8× | 121 | 18/0/0 | 2/1/0 | 599,998 | 541.9 | 2.259 | 100/102 | 20.06/17.09/21.17; 21.82/17.50/21.29 |
| 8× | 97 | 18/0/20 | 2/1/0 | 497,399 | 475.5 | 1.882 | 100/102 | 21.82/17.50/21.29 |
| 8× | 97 | 18/0/20 | 4/1/0 | 350,971 | 395.3 | 1.106 | 100/101 | 21.82/17.50/21.29; 21.03/17.41/21.24 |
| 8× | 97 | 18/0/20 | 8/1/0 | 317,564 | 391.7 | 1.009 | 100/100 | 21.03/17.41/21.24 |
| 8× | 97 | 18/0/20 | 4/64/0 | 336,156 | 652.1 | 1.077 | 100/101 | 21.35/17.54/21.26 |
| 8× | 97 | 18/0/20 | 4/64/4 | 336,474 | 391.6 | 1.056 | 100/101 | 21.35/17.54/21.26; 23.08/17.96/21.39 |
| 8× | 97 | 18/0/20 | 4/64/7 | 363,047 | 393.9 | 1.066 | 100/101 | 23.08/17.96/21.39 |
| 16× | 88 | 18/0/20 | 4/64/4 | 339,335 | 680.8 | 1.092 | 100/100 | 21.79/17.78/21.30 |
| 8× | 97 | 18/0/20 | 8/512/0 | 281,261 | 354.6 | 1.057 | 100/100 | 21.79/17.78/21.30; 21.97/17.88/21.32 |
| 8× | 94 | 18/2/22 | 16/512/0 | 270,839 | 445.8 | 1.179 | 100/101 | 21.97/17.88/21.32 |
| 16× | 84 | 20/3/24 | 8/256/0 | 269,357 | 888.1 | 0.892 | 100/102 | 21.97/17.88/21.32; 21.97/17.95/21.32 |
| 8× | 88 | 18/2/27 | 16/512/0 | **254,545** | 2,033.0 | 1.016 | 100/101 | 21.97/17.95/21.32; 20.85/17.78/21.25; 19.66/17.59/21.16 |

Smallest individual proof: **253,244 bytes**, 4.734 s prove and 1.016 ms verify (load 21.97/17.95/21.32); still 14% above 223,046 bytes. The 281 KB setting took only 0.355 s median; larger caps did not help.

**Why the original proofs are larger.** Both use BabyBear, but our quartic-extension proofs use Keccak rather than the receipt’s Poseidon2 and open each query across salted commitments and randomizing polynomials; the 2,633-column Keccak trace makes those openings particularly expensive. The original binary-fold sweep used 100 queries versus [RISC Zero’s](https://docs.rs/crate/risc0-zkp/3.0.6/source/src/lib.rs) 50 with 16-way folding on its already-recursed receipt; these are not matched security configurations.

**Shrink-wrapping (estimates, not measured).** Put the inner verifier—including transcript, FRI/Merkle checks and binding to the public statement and allowed circuit—inside a small outer AIR. A hiding wrapper can replace expensive wide openings with narrower ones, but using the same STARK does not automatically shrink anything: the outer trace can be larger, and still pays its own query/authentication overhead. An aggressive **100–200 KB** at roughly 100 classical bits (about 1.1–2.2× below today’s receipt) is a design target, not a lower bound: our tuned narrow FRI proof is ~250 KB, while the [WHIR paper](https://eprint.iacr.org/2024/1586) reports 63 KiB for a 100-bit PCS benchmark, not a full hiding STARK. WHIR-style tests can cut authentication/query overhead, but need a hiding integration and audit; a 10× single-proof reduction is not established. [Groth16](https://eprint.iacr.org/2016/260) can reduce the outer proof to three group elements but is not post-quantum. Folding ten or more users into one receipt can cut **bytes per user** by an order of magnitude, excluding public data; it does not make an individual receipt that small.
