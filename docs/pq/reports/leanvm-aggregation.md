# leanSPHINCS aggregation on an Apple M4 Max

Commit: `b813e6792f81be77b6b6bef8baae539a0426fe48`. MacBook Pro, Apple M4 Max, 14 physical cores (10 performance and 4 efficiency; one hardware thread per core), 36 GB RAM, macOS 27.2 (`26B123`). `system_profiler` provided hardware details because direct `sysctl` queries were denied in this session. The release build used `-C target-cpu=native` (`.cargo/config.toml:10-11`, confirmed in verbose rustc output). No custom `RUSTC_WRAPPER` or tier override was supplied. Explicitly requested 14 threads including the dispatcher for “all threads”; the experimental default of `0` can reserve a performance core (`crates/experimental_prover/parallel/src/topology.rs:31-65`).

Build with `cargo build --release --locked -p leanvm-bench --example measure_sphincs -v`; run `target/release/examples/measure_sphincs prepare experimental 2000 14 1 false` to populate the upstream deterministic signer cache. Every benchmark command is in [the raw log](leanvm-aggregation-raw.txt), including build output and each sample. The existing CLI reports means and rounded KiB, so the example calls the same aggregation API and reports exact serialized byte counts, separate load readings, and raw durations. Each proving row discards a warmup and reports the median of three wall-clock calls from copying cached signature inputs through returning the proof. Verification is the median of three `AggregateProof::verify` calls on in-memory proof and claims objects (no wire decoding). Peak RSS is the process high-water mark in bytes, including warmup, retained memory, and inputs, not the isolated incremental memory of a proof. The parent recursion timing excludes child creation and validation, but its RSS can include them.

Each timing cell shows `median ms (1-minute uptime loads in sample order)` unless noted otherwise. Headline proving samples (sections 1 and 7) retried the load reading up to three times, waiting 2 s each time when above 4. All remained above 4 and are **noisy**. Other measurements also ran under load and are not controlled cross-configuration comparisons.

## 1. Leaf proof sweep

Experimental, 14 threads, `--log-inv-rate 1` equivalent. All nine sizes verified. The first combined run hit the shell tool’s 210 s timeout during N=2000; a separate N=2000 run completed all samples.
| N | Prove ms (load) (noisy) | Peak RSS bytes | Proof bytes | Verify ms (load) | Claims bytes |
| --- | --- | --- | --- | --- | --- |
| 1 | 52.533 (24.90, 23.95, 22.67) | 313196544 | 236304 | 5.397 (24.90, 23.95, 22.67) | 81 |
| 8 | 65.113 (21.48, 21.36, 20.29) | 338690048 | 221824 | 5.359 (21.48, 21.36, 20.29) | 529 |
| 32 | 192.265 (19.47, 17.22, 16.97) | 587612160 | 259008 | 7.018 (19.47, 17.22, 16.97) | 2065 |
| 64 | 234.100 (21.42, 21.38, 20.31) | 932773888 | 278336 | 7.176 (21.42, 21.38, 20.31) | 4113 |
| 128 | 397.500 (19.86, 18.59, 17.66) | 1698971648 | 289888 | 5.823 (19.86, 18.59, 17.66) | 8209 |
| 250 | 679.872 (16.17, 15.12, 14.29) | 2468085760 | 280432 | 6.739 (16.17, 15.19, 14.29) | 16017 |
| 500 | 1662.165 (14.14, 13.41, 15.17) | 5708693504 | 289680 | 7.669 (14.14, 14.58, 15.17) | 32017 |
| 1000 | 4529.469 (15.82, 15.94, 14.42) | 8747565056 | 312944 | 7.937 (16.71, 15.38, 14.42) | 64017 |
| 2000 | 10311.185 (15.37, 20.29, 20.90) | 12467060736 | 325984 | 10.789 (20.76, 21.50, 22.73) | 128017 |

## 2. Prover comparison

14 threads, inverse-rate logarithm 1. Both provers returned the same proof byte counts for these inputs.
| N | Prover | Prove ms (load) | Peak RSS bytes | Proof bytes | Verify ms (load) |
| --- | --- | --- | --- | --- | --- |
| 128 | experimental | 397.500 (19.86, 18.59, 17.66) | 1698971648 | 289888 | 5.823 (19.86, 18.59, 17.66) |
| 128 | stable | 767.349 (21.39, 21.39, 21.39) | 2047819776 | 289888 | 5.865 (21.39, 21.39, 21.39) |
| 500 | experimental | 1662.165 (14.14, 13.41, 15.17) | 5708693504 | 289680 | 7.669 (14.14, 14.58, 15.17) |
| 500 | stable | 2462.180 (22.32, 22.32, 23.90) | 5874008064 | 289680 | 6.017 (22.32, 23.90, 23.90) |

## 3. Thread scaling

Experimental, inverse-rate logarithm 1.
| N | Threads | Prove ms (load) | Peak RSS bytes | Proof bytes | Verify ms (load) |
| --- | --- | --- | --- | --- | --- |
| 128 | 1 | 2880.258 (22.62, 22.62, 22.65) | 1622704128 | 289888 | 5.913 (22.62, 22.65, 24.20) |
| 128 | 2 | 1551.112 (24.51, 24.51, 24.46) | 1661714432 | 289888 | 7.171 (24.51, 24.46, 24.46) |
| 128 | 4 | 854.832 (27.23, 27.23, 27.23) | 1698234368 | 289888 | 5.963 (27.23, 27.23, 26.17) |
| 128 | 8 | 515.309 (26.17, 26.17, 26.17) | 1649459200 | 289888 | 6.282 (26.17, 26.17, 26.17) |
| 128 | 14 | 397.500 (19.86, 18.59, 17.66) | 1698971648 | 289888 | 5.823 (19.86, 18.59, 17.66) |
| 500 | 1 | 9031.269 (25.21, 23.26, 20.68) | 5600706560 | 289680 | 6.209 (23.26, 20.68, 18.87) |
| 500 | 2 | 4242.154 (18.24, 17.42, 17.42) | 5664866304 | 289680 | 5.818 (17.42, 17.42, 16.66) |
| 500 | 4 | 2254.222 (16.13, 16.13, 15.88) | 5669257216 | 289680 | 5.851 (16.13, 15.88, 15.88) |
| 500 | 8 | 1474.383 (15.73, 15.73, 15.73) | 5791203328 | 289680 | 6.160 (15.73, 15.73, 16.07) |
| 500 | 14 | 1662.165 (14.14, 13.41, 15.17) | 5708693504 | 289680 | 7.669 (14.14, 14.58, 15.17) |

## 4. Inverse-rate sweep

Experimental, N=500, 14 threads.
| Log inverse rate | Prove ms (load) | Peak RSS bytes | Proof bytes | Verify ms (load) |
| --- | --- | --- | --- | --- |
| 1 | 1662.165 (14.14, 13.41, 15.17) | 5708693504 | 289680 | 7.669 (14.14, 14.58, 15.17) |
| 2 | 2224.965 (15.58, 16.34, 16.34) | 8650522624 | 210248 | 6.601 (16.34, 16.34, 19.03) |
| 3 | 3216.934 (19.67, 20.34, 20.34) | 11858624512 | 179368 | 6.520 (20.34, 20.34, 21.27) |
| 4 | 14380.524 (24.85, 28.16, 27.08) | 11971854336 | 163640 | 34.141 (28.16, 27.08, 28.54) |

## 5. Recursion

Experimental, 14 threads. Each independently verified child is a leaf for one distinct leanSPHINCS signature. Both leaf and parent use inverse-rate logarithm 1. This measures just the merge; different child proof shapes can change the cost.
| Merge | Prove ms (load) | Peak RSS bytes | Proof bytes | Verify ms (load) |
| --- | --- | --- | --- | --- |
| 2-to-1 | 196.157 (26.74, 26.74, 26.74) | 863125504 | 265952 | 8.299 (26.74, 26.74, 26.74) |
| 16-to-1 | 1110.545 (26.74, 26.74, 26.44) | 4728668160 | 299056 | 8.775 (26.74, 26.44, 26.44) |

## 6. Native verification without aggregation

One calling thread, cached distinct signatures, three full passes using `lean_sphincs::verify`. Divide each wall time by 2,000 for per-signature cost. No decoding, signing, or proof verification in this timed loop.
| Signatures per pass | Batch median ms (load) | Median µs/signature (load) |
| --- | --- | --- |
| 2000 | 194.153 (22.73, 22.73, 21.95) | 97.076 (22.73, 22.73, 21.95) |

At N=500, the per-signature baseline projects to 48.538 ms on one thread (baseline loads 22.73, 22.73, 21.95); the experimental leaf proof actually verified in 7.669 ms (loads 14.14, 14.58, 15.17). This is a comparison of the measured workloads, not a load-controlled speedup.

## 7. Largest observed sizes below the targets

Use median of three as the threshold predicate, on 14 threads, experimental, inverse-rate logarithm 1. These are the largest *measured* sizes below the thresholds, not proven maxima. Nonmonotonic measured latencies under shared load prevent a defensible binary search or extrapolation to an exact capacity. The adjacent sampled failures are not upper bounds.
| Budget (ms) | Largest observed N below | Prove ms (load) (noisy) | Next larger sampled N | Prove ms (load) (noisy) |
| --- | --- | --- | --- | --- |
| 150 | 34 | 137.378 (15.54, 16.15, 17.90) | 36 | 921.010 (21.18, 24.05, 26.92) |
| 1000 | 330 | 992.655 (35.89, 33.89, 31.32) | 340 | 1446.585 (30.31, 29.88, 30.60) |

Additional probes beyond section 1:
| N | Prove ms (load) (noisy) |
| --- | --- |
| 16 | 112.465 (21.30, 20.40, 19.25) |
| 24 | 146.728 (18.79, 20.25, 19.27) |
| 28 | 119.499 (17.85, 18.59, 17.82) |
| 31 | 144.857 (16.31, 15.89, 15.42) |
| 33 | 441.356 (20.53, 21.76, 23.30) |
| 34 | 137.378 (15.54, 16.15, 17.90) |
| 36 | 921.010 (21.18, 24.05, 26.92) |
| 40 | 477.055 (22.00, 20.64, 26.07) |
| 48 | 1007.009 (26.95, 28.37, 26.51) |
| 56 | 240.639 (25.59, 26.45, 24.97) |
| 260 | 3958.380 (23.94, 25.15, 27.76) |
| 270 | 853.060 (30.89, 29.13, 25.66) |
| 280 | 703.151 (23.03, 21.67, 20.33) |
| 290 | 887.045 (18.14, 17.89, 15.91) |
| 300 | 1968.161 (18.33, 21.75, 26.48) |
| 310 | 4048.846 (32.91, 35.15, 34.60) |
| 320 | 3709.876 (42.06, 41.17, 38.05) |
| 330 | 992.655 (35.89, 33.89, 31.32) |
| 340 | 1446.585 (30.31, 29.88, 30.60) |
| 350 | 1283.678 (25.55, 23.07, 22.98) |
| 375 | 1581.026 (28.11, 26.74, 28.51) |
| 400 | 1132.322 (20.28, 18.37, 17.46) |
| 450 | 1492.180 (18.53, 18.06, 20.61) |

## Source answers

**Leaf limits.** No fixed leanSPHINCS signature-count cap appears in the aggregation input checks. `aggregate` accepts a vector, checks the rate and child count, sorts the raw claims and passes the raw signature count as a guest hint (`crates/aggregation/src/node.rs:41-62,93-106,138-151`). The guest iterates the raw signatures (`guests/lean_ethereum.py:5137-5146`). `MAX_RECURSIONS = 16` limits children, not raw signatures (`crates/aggregation/src/lib.rs:64`). The effective ceiling comes from VM resources and host memory, including a maximum stack log of 30 (`crates/verifier/src/layout.rs:94`), the executor step limit (`crates/experimental_prover/lean_vm_core/src/cpu/execute.rs:190,962`), and rejection of an oversized layout (`crates/experimental_prover/lean_vm_core/src/cpu/mod.rs:215`, `crates/stable_prover/lean_vm_core/src/cpu/mod.rs:155`). This does not give a universal N independent of the rest of the node’s input.

**Verifier linkage and initialization.** An application can depend on just `lean_vm` for the public proof/claims API (`crates/lean_vm/src/lib.rs:13-16`), or on `aggregation` directly for that wrapper. `cargo tree --locked -p aggregation -e normal` resolves the wrapper plus these leanVM crates: `claims`, `verifier`, `isa`, `keccak256`, `fiat_shamir_prover`, `zkdsl_compiler`, `lean_xmss`, `lean_sphincs`, `lean_da`, `stable_lean_vm_core`, `stable_pcs`, `stable_primitives`, `stable_parallel`, and `stable_keccak_gkr` (`crates/aggregation/Cargo.toml:10-24`). External normal wrapper dependencies resolve to `tracing`, `tracing-core`, `tracing-attributes`, `once_cell`, `pin-project-lite`, `proc-macro2`, `quote`, `syn`, and `unicode-ident`, including build-time proc macros. The default `lean_vm` facade additionally brings in `lean_vrf`; no experimental prover feature is needed (`crates/lean_vm/Cargo.toml:9-19`). These are Cargo dependencies, not a claim about which symbols survive release link-time optimization.

The dependency-free `verifier` alone checks the **raw VM proof** given trusted bytecode and the 32-byte public input (`crates/verifier/Cargo.toml:11`, `crates/verifier/src/lib.rs:193-203`). The aggregate wrapper also checks sorted claims, reconstructs the public input and checks the deferred bytecode evaluation (`crates/aggregation/src/proof.rs:40-42,60-71`, `crates/aggregation/src/deferred.rs:42-56`). Its decode and verify paths trigger compilation lazily if needed (`crates/aggregation/src/proof.rs:50-66`, `crates/aggregation/src/deferred.rs:131`, `crates/aggregation/src/guest.rs:21-35`). Thus there is no separate required `setup()` call for verification, but the shipped wrapper does need the compiled guest; the first cold operation can pay for building it. `setup()` pays it up front and also starts the prover (`crates/lean_vm/src/lib.rs:23-32`). These are single cold samples in fresh processes, not full cold proof-decode/verify latencies.
| Cold operation | Wall ms (load) |
| --- | --- |
| Guest only | 496.245 (22.73) |
| Experimental setup sequence | 515.663 (22.73) |
| Stable setup sequence | 519.220 (22.73) |

**Concurrency.** Multi-threaded proving uses a process-global pool, not an application-supplied executor (`crates/experimental_prover/parallel/src/lib.rs:123-165`, `crates/stable_prover/parallel/src/lib.rs:89-117`). One thread is sequential and does not spawn a pool of workers. The function-local static mutex in `aggregation::aggregate` serializes all aggregate calls within the process, independent of prover selection (`crates/aggregation/src/node.rs:41-51`). Two separate processes are not serialized by this lock, but their shared memory and CPU costs were not measured.

**Public claims and bytes.** The claims travel separately from the proof. `AggregateClaims::to_bytes` emits `u64le(xmss_count) || xmss_pairs || u64le(sphincs_count) || sphincs_pairs || DA_flag [|| 32-byte root]`, with `00` for absent DA and `01` for present DA. Each strictly sorted list stores `32-byte public key || 32-byte message` per pair. A leanSPHINCS public key is `16-byte PK.seed || 16-byte PK.root`; no signature bytes appear in the claims (`crates/claims/src/lib.rs:13-23,38-47,66-79`, `crates/lean_sphincs/src/scheme.rs:19-32`, `crates/lean_sphincs/src/lib.rs:87`). A leanSPHINCS-only leaf publishing N distinct `(key,message)` pairs with no DA thus uses **17 + 64N bytes**, as observed in section 1. The proof bytes include their own deferred bytecode claim as described in `crates/aggregation/src/proof.rs:19-25`; the table does not add the claims bytes to them.

The raw VM public input is exactly 32 bytes: `Keccak256(guest Fiat-Shamir IV || Keccak256(concat(xmss_pairs)) || Keccak256(concat(sphincs_pairs)) || DA_digest || deferred_point_coordinates || deferred_value)`. Each deferred field word is 16 bytes (two little-endian `u64` limbs); the DA digest is 32 zero bytes when absent. Empty lists hash the empty string. No claim counts, flag bytes, or separate domain tag are inside that statement preimage. See `crates/aggregation/src/statement.rs:32-47,58-89`, `crates/aggregation/src/cells.rs:16-27`, `crates/aggregation/src/guest.rs:38-41`, `crates/verifier/src/da.rs:36-43`, and `crates/stable_prover/lean_vm_core/src/cpu/mod.rs:258-261`.

## What this means for 200 ms blocks

The warm proving medians at N=1, 8 and 32 in the main sweep were below 200 ms. N=32 left less than 8 ms at the median for all other block work, and N=64 through N=2000 missed 200 ms in that sweep. Selected extra sizes can also fit in some runs; these data do not support a reliable cutoff or a latency guarantee. A 2-to-1 merge alone had a median just below 200 ms, excluding both child proofs; a 16-to-1 merge exceeded 1 s. The cold guest build alone exceeded 200 ms. For the measured larger batches, producing the proof after block publication is consistent with these data; the measurements do not establish the capacity of an idle or different sequencer. Warm aggregate verification was in the single-digit milliseconds for most configurations and did not remove the need to pass the expected claims.
