# Zenith transaction signatures: L1 data-availability measurements

This report measures the L1 data posted for post-quantum and classical L2 value transfers. The action harness executes and batches one L2 block of each kind and verifies that the L1 data re-derives the same L2 block. The sizing projections at the end were computed, not executed.

- Base commit: `6919f7b8e16db1d6a4fea6922f662139d202e987`, plus the action-test commit that follows it.
- Machine: MacBook Pro, Apple M4 Max, 14 cores (10 performance, 4 efficiency), 36 GB RAM, macOS 27.2 (`26B123`), Rust 1.96.0.
- Reproduce from the Base repository root:

  ```sh
  CARGO_PROFILE_RELEASE_LTO=false cargo nextest run --release --offline --locked -p base-action-harness --test pq -E 'test(=da::measure_pq_da)' --run-ignored only --nocapture
  ```

## Measured

The production batcher uses **Single batches** (no span switch in the encoder) and default **Brotli quality 9**, once with default blob DA and once with calldata DA. Each row has N distinct senders and recipients, with a distinct payer per sponsored transaction. Each Blob/Calldata pair uses the same signed transaction bytes. `Raw B/tx` is the average raw typed transaction length before batch encoding. `Frame data B` sums the compressed channel bytes carried by the posted frames, excluding frame headers. `Physical posted B` counts full padded blob bytes or the complete calldata (derivation version plus serialized frames), excluding the L1 transaction envelope, commitments, and proofs. `Frame/raw` divides total frame data by total raw typed transaction bytes; fixed batch overhead can make it greater than 1.

One on-chain EIP-4844 blob is 131,072 bytes (`alloy_eips::eip4844::BYTES_PER_BLOB`). OP blob encoding leaves 130,044 bytes (`EncoderConfig::BLOB_MAX_DATA_SIZE`); subtract its 1-byte derivation version and 23-byte `Frame::ENCODED_OVERHEAD` to get 130,020 usable bytes for a full frame. `Tx/blob = 130020 / (Frame data B/N)` and `Blobs/1k tx = 1000 / (Tx/blob)`. These are continuous-packing estimates, not integer blob counts for individual batches. For calldata rows the estimate shows the equivalent blob capacity, not a blob actually posted.

| Kind | DA | N | Raw B/tx | Frame data B | Physical posted B | Frame data B/tx | Frame/raw | Tx/blob | Blobs/1k tx |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Eip1559 | Blob | 1 | 112.00 | 194 | 131072 | 194.00 | 1.7321 | 670.21 | 1.49 |
| Eip1559 | Calldata | 1 | 112.00 | 194 | 218 | 194.00 | 1.7321 | 670.21 | 1.49 |
| Eip1559 | Blob | 10 | 112.00 | 1011 | 131072 | 101.10 | 0.9027 | 1286.05 | 0.78 |
| Eip1559 | Calldata | 10 | 112.00 | 1011 | 1035 | 101.10 | 0.9027 | 1286.05 | 0.78 |
| Eip1559 | Blob | 100 | 111.99 | 8863 | 131072 | 88.63 | 0.7914 | 1467.00 | 0.68 |
| Eip1559 | Calldata | 100 | 111.99 | 8863 | 8887 | 88.63 | 0.7914 | 1467.00 | 0.68 |
| BareK1 | Blob | 1 | 123.00 | 205 | 131072 | 205.00 | 1.6667 | 634.24 | 1.58 |
| BareK1 | Calldata | 1 | 123.00 | 205 | 229 | 205.00 | 1.6667 | 634.24 | 1.58 |
| BareK1 | Blob | 10 | 123.00 | 1012 | 131072 | 101.20 | 0.8228 | 1284.78 | 0.78 |
| BareK1 | Calldata | 10 | 123.00 | 1012 | 1036 | 101.20 | 0.8228 | 1284.78 | 0.78 |
| BareK1 | Blob | 100 | 123.00 | 8771 | 131072 | 87.71 | 0.7131 | 1482.39 | 0.67 |
| BareK1 | Calldata | 100 | 123.00 | 8771 | 8795 | 87.71 | 0.7131 | 1482.39 | 0.67 |
| NamedK1 | Blob | 1 | 163.00 | 243 | 131072 | 243.00 | 1.4908 | 535.06 | 1.87 |
| NamedK1 | Calldata | 1 | 163.00 | 243 | 267 | 243.00 | 1.4908 | 535.06 | 1.87 |
| NamedK1 | Blob | 10 | 163.00 | 1229 | 131072 | 122.90 | 0.7540 | 1057.93 | 0.95 |
| NamedK1 | Calldata | 10 | 163.00 | 1229 | 1253 | 122.90 | 0.7540 | 1057.93 | 0.95 |
| NamedK1 | Blob | 100 | 163.00 | 10908 | 131072 | 109.08 | 0.6692 | 1191.97 | 0.84 |
| NamedK1 | Calldata | 100 | 163.00 | 10908 | 10932 | 109.08 | 0.6692 | 1191.97 | 0.84 |
| Falcon | Blob | 1 | 1663.00 | 1749 | 131072 | 1749.00 | 1.0517 | 74.34 | 13.45 |
| Falcon | Calldata | 1 | 1663.00 | 1749 | 1773 | 1749.00 | 1.0517 | 74.34 | 13.45 |
| Falcon | Blob | 10 | 1663.00 | 16181 | 131072 | 1618.10 | 0.9730 | 80.35 | 12.45 |
| Falcon | Calldata | 10 | 1663.00 | 16181 | 16205 | 1618.10 | 0.9730 | 80.35 | 12.45 |
| Falcon | Blob | 100 | 1663.00 | 160026 | 262144 | 1600.26 | 0.9623 | 81.25 | 12.31 |
| Falcon | Calldata | 100 | 1663.00 | 160026 | 160074 | 1600.26 | 0.9623 | 81.25 | 12.31 |
| LeanSphincs | Blob | 1 | 7872.00 | 7958 | 131072 | 7958.00 | 1.0109 | 16.34 | 61.21 |
| LeanSphincs | Calldata | 1 | 7872.00 | 7958 | 7982 | 7958.00 | 1.0109 | 16.34 | 61.21 |
| LeanSphincs | Blob | 10 | 7872.00 | 78837 | 131072 | 7883.70 | 1.0015 | 16.49 | 60.63 |
| LeanSphincs | Calldata | 10 | 7872.00 | 78837 | 78861 | 7883.70 | 1.0015 | 16.49 | 60.63 |
| LeanSphincs | Blob | 100 | 7872.00 | 787587 | 917504 | 7875.87 | 1.0005 | 16.51 | 60.57 |
| LeanSphincs | Calldata | 100 | 7872.00 | 787587 | 787755 | 7875.87 | 1.0005 | 16.51 | 60.57 |
| FalconPayer | Blob | 1 | 1729.00 | 1815 | 131072 | 1815.00 | 1.0497 | 71.64 | 13.96 |
| FalconPayer | Calldata | 1 | 1729.00 | 1815 | 1839 | 1815.00 | 1.0497 | 71.64 | 13.96 |
| FalconPayer | Blob | 10 | 1729.00 | 16797 | 131072 | 1679.70 | 0.9715 | 77.41 | 12.92 |
| FalconPayer | Calldata | 10 | 1729.00 | 16797 | 16821 | 1679.70 | 0.9715 | 77.41 | 12.92 |
| FalconPayer | Blob | 100 | 1729.00 | 166544 | 262144 | 1665.44 | 0.9632 | 78.07 | 12.81 |
| FalconPayer | Calldata | 100 | 1729.00 | 166544 | 166592 | 1665.44 | 0.9632 | 78.07 | 12.81 |

At N=100, the baseline is 88.63 compressed frame bytes per transfer; bare and named Base k1 transfers are 87.71 and 109.08 B/tx. Named Falcon reaches 1,600.26 B/tx (about 18× baseline), Falcon sponsorship 1,665.44 B/tx (about 19×), and leanSPHINCS 7,875.87 B/tx (about 89×). The 100-transfer EIP-1559, Falcon, and leanSPHINCS batches physically post 1, 2, and 7 blobs, respectively; leanSPHINCS barely compresses at all, so denser batching chiefly amortizes framing and unused blob capacity. Larger authorization data raises the DA component of fees at like-for-like prices and packing; these byte counts are not a fee quote and do not price L1 execution or calldata byte composition.

## Computed, not posted

Start from the measured N=100 transaction fixtures and recompute their raw RLP lengths with the selected field removed, including changes to length prefixes. Falcon drops each 897-byte public key while retaining the authenticator and 666-byte signature; the one-time key registration is not costed. leanSPHINCS drops each 7,740-byte signature while retaining the authenticator and 32-byte key, then adds one opaque, uncompressible 290,000-byte shared proof per batch (rounded figure from [the leanVM measurements](leanvm-aggregation.md)). No new format was executed; the estimates exclude batch framing, proof/claim encoding beyond the stated proof bytes, and any compression of the remaining transaction fields. N=1,000 and 10,000 are arithmetic projections, not evidence that a proof of that size can be produced for those batch sizes.

| Hypothesis | N | Tx bytes without removed field | Proof bytes | Total bytes | Bytes/tx |
| --- | ---: | ---: | ---: | ---: | ---: |
| Falcon, registered keys | 100 | 766.00 | 0 | 76600 | 766.00 |
| leanSPHINCS, shared proof | 100 | 129.00 | 290000 | 302900 | 3029.00 |
| leanSPHINCS, shared proof | 1000 | 129.00 | 290000 | 419000 | 419.00 |
| leanSPHINCS, shared proof | 10000 | 129.00 | 290000 | 1580000 | 158.00 |

## Solidity 2-of-2 execution gas

From the passing debug `pq` action target (`--success-output immediate`). The valid call transfers value; the other calls revert without exhausting their gas. Everest bills the declared gas limit, so the receipt reports 1,000,000 for each call. The execution meter records the values below, including intrinsic gas and its applicable calldata floor.

| Scheme | PQ signature missing (gas) | PQ signature corrupted (gas) | Valid two-signature call (gas) |
| --- | ---: | ---: | ---: |
| Falcon-512 | 64,330 | 90,790 | 94,984 |
| leanSPHINCS | 41,810 | 338,010 | 338,010 |
