# Devnet load runs

Per-run detail behind [MEASUREMENTS.md section 6](../MEASUREMENTS.md#6-load-on-the-devnet). Docker devnet on the
devbox, release build, 200 ms blocks, 30-second runs, L2 gas limit 400,000,000, batcher data throttle disabled,
load generator on the same machine. Latency is submission to inclusion as seen by the load generator; block
build and transactions per block are the builder's own metrics.

## New schemes (`1cfb257e36`, Falcon-512 sequencer)

Run with [`scripts/nist-campaign.sh`](scripts/nist-campaign.sh) and [`scripts/nist-rerun.sh`](scripts/nist-rerun.sh) on 2026-12-14 (load average 5 to 260; the machine also runs a Base mainnet node). Each run funds its
senders once; at 0.2 ETH per sender the SLH-DSA-128f, SHAKE-128f and FAEST-128f runs above their ceilings ran
senders dry ("insufficient funds" rejections, then empty blocks), so those three were rerun at 2 ETH and only the
reruns count toward the ceilings. Rows marked superseded fell short of the offered rate only because of that. The FAEST rows are FAEST v3 (Commonware), rerun at `50a071e371` with [`scripts/cw-campaign.sh`](scripts/cw-campaign.sh) on 2026-12-17 (load average 4 to 41, [log](devnet-cw-campaign.txt)); FAEST v2 (`faest` 0.3) reached 80 (128s) and 485 (128f) TPS, capped by verification. "Rejected" counts submissions the pool refused and the generator retried.

| Scheme | Offered TPS | Achieved TPS | Load generator signing capacity, tx/s | Latency p50 / p99 | Transactions per block, p50 | Block build p50 / p99, ms | Confirmed / submitted | Sender funding | Shortfalls |
|---|---:|---:|---:|---|---:|---:|---|---|---|
| ML-DSA-44 | 1,000 | 999 | 50,079 | 201.2ms / 225.4ms | 200 | 13.1 / 17.9 | 29,975 / 29,975 (0 rejected) | 0.2 ETH | capacity=0, presign=0, rpc=0, chain=0 |
| ML-DSA-44 | 2,000 | 1,545 | 38,844 | 528.5ms / 9.8s | 308 | 16.6 / 26.3 | 51,300 / 51,300 (0 rejected) | 0.2 ETH | capacity=216, presign=352, rpc=0, chain=0 |
| ML-DSA-44 | 3,000 | 1,539 | 42,536 | 716.5ms / 23.3s | 308 | 17.2 / 23.7 | 46,172 / 46,172 (0 rejected) | 0.2 ETH | capacity=343, presign=361, rpc=0, chain=0 |
| ML-DSA-65 | 1,000 | 999 | 23,528 | 201.8ms / 220.1ms | 199 | 17.1 / 21.5 | 29,967 / 29,967 (0 rejected) | 0.2 ETH | capacity=0, presign=0, rpc=0, chain=0 |
| ML-DSA-65 | 2,000 | 1,095 | 25,541 | 616.4ms / 19.9s | 219 | 17.8 / 22.5 | 33,288 / 33,288 (0 rejected) | 0.2 ETH | capacity=329, presign=359, rpc=0, chain=0 |
| ML-DSA-87 | 700 | 700 | 23,715 | 138.9ms / 251.1ms | 131 | 16.8 / 22.4 | 21,001 / 21,001 (0 rejected) | 0.2 ETH | capacity=0, presign=0, rpc=0, chain=0 |
| ML-DSA-87 | 1,400 | 794 | 23,440 | 656.3ms / 18.8s | 159 | 16.9 / 26.1 | 25,398 / 25,398 (0 rejected) | 0.2 ETH | capacity=326, presign=362, rpc=2, chain=0 |
| SLH-DSA-SHA2-128f | 200 | 200 | 16,579 | 152.0ms / 211.6ms | 40 | 19.6 / 25.8 | 5,991 / 5,991 (0 rejected) | 0.2 ETH | capacity=0, presign=0, rpc=0, chain=0 |
| SLH-DSA-SHA2-128f (superseded: senders ran dry) | 400 | 317 | 15,090 | 524.2ms / 10.3s | 0 | 1.7 / 34.9 | 7,473 / 8,089 (3,912 rejected) | 0.2 ETH | capacity=17, presign=249, rpc=0, chain=0 |
| SLH-DSA-SHA2-128f | 400 | 336 | 14,496 | 598.9ms / 8.7s | 67 | 31.1 / 36.6 | 10,559 / 10,559 (0 rejected) | 2 ETH | capacity=128, presign=356, rpc=0, chain=0 |
| SLH-DSA-SHA2-128f | 600 | 334 | 13,817 | 632.6ms / 19.1s | 67 | 32.0 / 34.8 | 10,900 / 10,900 (0 rejected) | 2 ETH | capacity=361, presign=398, rpc=0, chain=0 |
| SLH-DSA-SHAKE-128s | 300 | 265 | 263 | 432.2ms / 653.9ms | 1 | 3.9 / 159.7 | 7,940 / 7,940 (0 rejected) | 0.2 ETH | capacity=0, presign=398, rpc=39, chain=0 |
| SLH-DSA-SHAKE-128s | 600 | 249 | 249 | 385.2ms / 491.0ms | 4 | 2.7 / 161.8 | 7,530 / 7,530 (0 rejected) | 0.2 ETH | capacity=0, presign=436, rpc=45, chain=0 |
| SLH-DSA-SHAKE-128f | 200 | 201 | 5,431 | 214.3ms / 295.3ms | 16 | 2.4 / 80.8 | 4,058 / 4,058 (1,943 rejected) | 0.2 ETH | capacity=0, presign=2, rpc=0, chain=0 |
| SLH-DSA-SHAKE-128f (superseded: senders ran dry) | 400 | 307 | 5,736 | 395.4ms / 7.7s | 0 | 1.6 / 145.4 | 3,802 / 4,194 (4,862 rejected) | 0.2 ETH | capacity=37, presign=33, rpc=5, chain=133 |
| SLH-DSA-SHAKE-128f | 300 | 300 | 5,273 | 224.2ms / 376.1ms | 50 | 98.3 / 143.8 | 8,994 / 8,994 (0 rejected) | 2 ETH | capacity=0, presign=0, rpc=0, chain=0 |
| SLH-DSA-SHAKE-128f | 500 | 335 | 4,734 | 899.7ms / 12.1s | 67 | 125.9 / 153.1 | 11,313 / 11,313 (0 rejected) | 2 ETH | capacity=259, presign=322, rpc=70, chain=0 |
| FAEST-128s (v3) | 400 | 397 | 5,503 | 247.0ms / 435.7ms | 65 | 113.8 / 153.8 | 11,981 / 11,981 (0 rejected) | 2 ETH | capacity=0, presign=0, rpc=0, chain=0 |
| FAEST-128s (v3) | 800 | 437 | 5,391 | 1.2s / 18.2s | 88 | 152.4 / 155.9 | 14,320 / 14,320 (0 rejected) | 2 ETH | capacity=318, presign=339, rpc=60, chain=0 |
| FAEST-128s (v3) | 1,200 | 442 | 5,817 | 1.4s / 28.1s | 84 | 152.2 / 155.0 | 13,976 / 13,976 (0 rejected) | 2 ETH | capacity=364, presign=359, rpc=91, chain=0 |
| FAEST-128f (v3) | 600 | 599 | 33,061 | 212.3ms / 242.4ms | 120 | 38.5 / 44.0 | 17,972 / 17,972 (0 rejected) | 2 ETH | capacity=0, presign=0, rpc=0, chain=0 |
| FAEST-128f (v3) | 1,000 | 1,000 | 20,157 | 202.3ms / 227.5ms | 200 | 59.8 / 67.8 | 30,001 / 30,001 (0 rejected) | 2 ETH | capacity=0, presign=0, rpc=0, chain=0 |
| FAEST-128f (v3) | 1,500 | 1,116 | 30,703 | 608.9ms / 10.8s | 223 | 65.3 / 77.5 | 35,697 / 35,697 (0 rejected) | 2 ETH | capacity=217, presign=326, rpc=7, chain=0 |

## SLH-DSA-SHA2-128s signed with `mach205` (`651c902323`)

`651c902323`, Falcon-512 sequencer, batcher data throttle disabled, 400M gas limit, 30-second runs, every
transfer carrying its 32-byte key and 7,856-byte signature (360,000 gas declared, 303,628 of it authentication).
The node verifies with `slh-dsa` 0.2; the load generator signs with `mach205` `ada2cd4` on all 32 threads of the
same machine, which also ran a Base mainnet node (load average 5 to 250 during the runs).

| Footprint scalar | Offered | Achieved | Load generator signing | Latency p50 / p99 | Confirmed |
|---|---|---|---|---|---|
| 400 (default) | 200 TPS | 199.9 TPS | 844 tx/s | 132 / 232 ms | 5,997 / 5,997 |
| 400 | 400 TPS | 399.2 TPS | 833 tx/s | 150 / 268 ms | 11,418 / 11,418 |
| 400 | 700 TPS | 690.3 TPS | 771 tx/s | 200 / 617 ms | 17,534 / 17,583 |
| 400 | 1,000 TPS | 699.4 TPS | 761 tx/s | 283 ms / 11.5 s | 21,402 / 21,717 |
| 100 | 1,200 TPS | 762.0 TPS | 763 tx/s | 343 / 427 ms | 22,860 / 22,860 |
| 100 | 1,600 TPS | 762.7 TPS | 766 tx/s | 377 / 515 ms | 22,880 / 22,880 |
| 100 | 2,400 TPS | 769.1 TPS | 774 tx/s | 481 / 637 ms | 22,920 / 22,920 |

- **The chain kept up with everything the load generator could sign.** At the default scalar the footprint
  allows about 147 of these transfers per block (735 TPS), and the 1,000 TPS run queued at that limit. With the
  scalar at 100 the builder reported no capacity shortfall, and achieved throughput equalled the signing rate.
- **Signing, not verification, is the limit.** `mach205` signs at 45 transactions per second per core when
  idle; sharing 32 threads with the node it sustained 760–840 per second, 7.7 times the 99 leanSPHINCS
  transactions per second measured earlier on the same harness. Node-side verification at 105 µs (`slh-dsa`) is about 80 ms of CPU per second at
  770 TPS, spread across sender-recovery threads.
- **Higher rates need signing elsewhere.** The gas limit allows about 1,100 such transfers per block and the
  scalar-100 footprint about 590 (about 2,900 TPS). Reaching that needs presigning before the run or a second
  signing machine (the M4 Max GPU signs a 16-batch at 0.82 ms per signature, about 1,200 per second).
- Some runs logged rejected submissions ("insufficient funds", 584 to 1,972 per run, resubmitted later) because
  each sender was funded with 0.05 ETH; every offered transfer that was not left in the buffer at the end was
  confirmed.

## Earlier schemes

All runs. Achieved rate with the offered rate in brackets where they differ; build is p50 / p99, with
execution p50 in brackets where recorded.

| Workload | Sequencer | Achieved (offered) | Latency p50 / p99 | Transactions per block, p50 | Block build | Block-to-block p99 / max | Block bytes, mean / max | Run |
|---|---|---|---|---|---|---|---|---|
| named secp256k1 | Falcon-512 | 1,000 TPS | 201 / 218 ms | n/a | 11.5 ms (7.6 ms) | n/a | 29 KB / 43 KB | matrix |
| named secp256k1 | Falcon-512 | 3,000 TPS | 148 / 212 ms | n/a | 25.3 ms (19.6 ms) | n/a | 73 KB / 128 KB | matrix |
| named secp256k1 | Falcon-512 | 3,000 TPS | 201 / 242 ms | 599 | 27.9 / 35.8 ms | 210 / 233 ms | n/a / 122 KB | `c90fe07a83` |
| named secp256k1 | leanSPHINCS | 998 TPS | 150 / 211 ms | n/a | 11.2 ms (7.5 ms) | n/a | 29 KB / 43 KB | matrix |
| Falcon-512, full form | Falcon-512 | 1,000 TPS | 138 / 201 ms | n/a | 8.5 ms (4.4 ms) | n/a | 280 KB / 448 KB | matrix |
| Falcon-512, full form | Falcon-512 | 2,000 TPS | 210 / 227 ms | n/a | 14.8 ms (8.2 ms) | n/a | 458 KB / 801 KB | matrix |
| Falcon-512, full form | Falcon-512 | 1,998 TPS (2,000) | 203 / 231 ms | 399 | 15.2 / 23.2 ms | 208 / 229 ms | n/a / 978 KB | `c90fe07a83` |
| Falcon-512, full form | Falcon-512 | 1,997 TPS (2,000) | 134 / 211 ms | 399 | 14.3 / 17.3 ms | 204 / 219 ms | 666 KB / 717 KB | `fd2643507e` |
| Falcon-512, full form | Falcon-512 | 3,613 TPS (4,000) | 422 ms / 5.8 s | 722 | 19.7 / 32.9 ms | 214 / 235 ms | n/a / 1,209 KB | `c90fe07a83` |
| Falcon-512, full form | Falcon-512 | 3,615 TPS (6,000) | 590 ms / 13.0 s | 722 | 20.4 / 34.8 ms | 214 / 247 ms | n/a / 1,209 KB | `c90fe07a83` |
| Falcon-512, full form | leanSPHINCS | 999 TPS | 126 / 201 ms | n/a | 8.5 ms (4.4 ms) | n/a | 279 KB / 510 KB | matrix |
| Falcon-512, full form | leanSPHINCS | 1,997 TPS | 200 / 237 ms | n/a | 16.0 ms (9.5 ms) | n/a | 457 KB / 781 KB | matrix |
| Falcon-512, registered key | Falcon-512 | 1,997 TPS (2,000) | 130 / 201 ms | 400 | 14.8 / 17.1 ms | 205 / 302 ms | 294 KB / 387 KB | `fd2643507e` |
| Falcon-512, registered key | Falcon-512 | 3,995 TPS (4,000) | 196 / 220 ms | 799 | 25.6 / 30.6 ms | 209 / 241 ms | 579 KB / 711 KB | `fd2643507e` |
| Falcon-512, registered key | Falcon-512 | 5,996 TPS (6,000) | 210 / 231 ms | 1,199 | 37.1 / 44.6 ms | 207 / 253 ms | 857 KB / 1,243 KB | `fd2643507e` |
| Falcon-512, registered key | Falcon-512 | 7,947 TPS (8,000) | 199 ms / 1.05 s | 1,470 | 47.0 / 67.2 ms | 224 / 303 ms | 1,115 KB / 1,271 KB | `fd2643507e` |
| Falcon-512, registered key | Falcon-512 | 8,176 TPS (10,000) | 379 ms / 7.2 s | 1,640 | 44.5 / 64.2 ms | 227 / 247 ms | 1,186 KB / 1,271 KB | `fd2643507e` |
| native 2-of-2, secp256k1 + Falcon-512 | Falcon-512 | 499 TPS | 199 / 250 ms | n/a | n/a | n/a | n/a | matrix |
| leanSPHINCS | Falcon-512 | 50 TPS | 114 / 218 ms | n/a | n/a | n/a | 58 KB / 119 KB | matrix |
| leanSPHINCS | Falcon-512 | 96 TPS | 181 / 305 ms | n/a | n/a | n/a | 104 KB / 805 KB | matrix |
| leanSPHINCS | Falcon-512 | 99 TPS (100) | 195 / 316 ms | n/a | n/a | 267 / 302 ms | n/a / 821 KB | `c90fe07a83` |
| leanSPHINCS | leanSPHINCS | 50 TPS | 116 / 230 ms | n/a | n/a | n/a | 58 KB / 127 KB | matrix |

