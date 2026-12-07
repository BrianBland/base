# Base PQ aggregator

`base-pq-aggregator` measures off-path aggregation of leanSPHINCS transaction signatures on a Base devnet. It fetches raw L2 transactions, builds and verifies leanVM proofs, and estimates L1 bytes. It does not change unsafe blocks, submit proofs to a batcher, implement witness segregation, or support recursive merging.

```sh
cd etc/tools/pq-aggregator
RUSTFLAGS='-C target-cpu=native' cargo +1.100.1 build --locked --release -p base-pq-aggregator
RUSTFLAGS='-C target-cpu=native' cargo +1.100.1 test --locked --release -p base-pq-aggregator
./target/release/base-pq-aggregator prove-range --rpc-url http://127.0.0.1:7545 --from 1 --to 100 --window 20 --out range-proofs
./target/release/base-pq-aggregator follow --rpc-url http://127.0.0.1:7545 --window-ms 2000 --blocks 100 --threads 8 --max-signatures-per-proof 512 --memory-budget-mib 8192 --out follow-proofs
./target/release/base-pq-aggregator verify --dir range-proofs
./target/release/base-pq-aggregator verify --dir follow-proofs --rpc-url http://127.0.0.1:7545
```

Native CPU flags are for the machine on which the binary will run. The prover uses one process and one global leanVM pool; `--threads` defaults to the available parallelism. The per-leaf cap is the lower of `--max-signatures-per-proof` (default 256) and the number of signatures estimated to fit in `--memory-budget-mib` (default 4096), using 512 MiB fixed headroom plus 11 MiB per signature. This is an estimate, not a hard RSS limit; reserve host headroom, including for RPC/window buffers and allocator retention. The RPC must serve `eth_blockNumber`, `eth_getBlockByNumber` and `eth_getRawTransactionByBlockHashAndIndex`, including batch requests. Use a trusted RPC. The tool checks raw transaction hashes and block continuity and fails on an observed reorg, rather than rolling back already-written artifacts; chain verification can detect if stored blocks are no longer canonical.

Range bounds are inclusive. Follow starts at the current head (included). Timestamp buckets are anchored at the first block's timestamp; the first block at or beyond a bucket boundary closes the prior window and belongs to a new one. The tool uses Base RPC's `timestampMs` when present, falling back to the one-second `timestamp` (which cannot subdivide blocks with the same timestamp). Unoccupied buckets are not emitted. SIGINT/SIGTERM or the block limit stops intake and flushes the last partial window; an in-flight RPC or proof is not interrupted.

```mermaid
flowchart LR
    A[Fetch consecutive blocks] --> B[Close window or flush on exit]
    B --> C[Extract signatures and recompute claims]
    C --> D[Prove and verify each leaf]
    D --> E[Write window artifacts and report]
```

The extractor uses Base's transaction and auth parsers, including configurable-account owner digests. Falcon-512 and secp256k1 are left untouched. Leaves preserve extraction order for partitioning, but leanVM claims within each leaf are sorted and deduplicated by key and digest. A window with no leanSPHINCS signatures produces no proof. With `--out`, each range has its own directory containing numbered `.proof` and `.claims` pairs and a `window.json` manifest written last; existing range directories are not overwritten. `verify` checks each pair, and with RPC also compares block hashes and recomputes the exact leaf partition and claims.

Per-window fields: `blocks` is the inclusive range; `transactions` counts all L2 transactions; `signatures` counts extracted leanSPHINCS witnesses; `signature_bytes` is the raw witness bytes replaced; `proof_bytes` and `claims_bytes` sum serialized leaf artifacts; `prove_ms` and `verify_ms` are summed wall times (the first prove includes cold initialization); `peak_rss_bytes` is the process high-water mark. Follow adds `lag_ms` (wall time at last successful verification minus the last block's Unix timestamp, possibly negative due to clock skew; `n/a` for proofless windows) and `queue_blocks` (latest observed head minus the last completed block, floored at zero). The summary reports processed windows and signatures, signatures per wall second including polling/startup, nearest-rank lag percentiles, and queue start/end/peak. `queue_growing` is a finite-run warning (a rising queue with no subsequent decrease, based on at least three samples), not a claim about infinite-run stability.

Follow also reports raw/proof/claims byte totals and mean L1 bytes per transaction, both across all observed transactions and across only transactions with aggregated signatures. The estimates compare raw encoded transaction bytes against raw bytes minus the removed signature bytes plus all window proof bytes, shared by the affected transactions. The estimates exclude the independently recomputable claims, RLP length changes, L1 framing, and compression. Small windows can cost more than raw signatures.
