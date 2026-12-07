# Account recovery on the devnet, driven from the playground

A secp256k1 account was recovered to a post-quantum owner with a proof of seed ownership, end to end, from
the playground's Recovery tab.

## Setup

- Docker devnet on the devbox: `zenith` mode, Falcon-512 sequencer, release images built from `b3ecdb72a5`,
  200 ms blocks. Two settings differ from the default devnet, and recovery needs both (see "What had to
  change"): the batcher's data throttle was disabled, and the L2 gas limit was raised to 400 million.
- Playground server and prover on the Mac (Apple M4 Max), reaching the devnet through an SSH tunnel. The
  prover is `seedproof` from `etc/tools/pq-recovery-prover`, built on the Mac, because the program identifier
  the node pins comes from that build.
- The page was driven in headless Chrome: generate a Falcon-512 key, derive the account, fund it, fix the
  transaction, prove, submit.

## Result

| Step | Outcome |
|---|---|
| Account | `m/44'/60'/0'/0/11` of the development mnemonic, `0x71be63f3384f5fb98995898a86b02fb2426c5788` |
| New owner | 1-of-1 configuration owned by a fresh Falcon-512 key, configuration hash `0x5df03e71…890c7106` |
| Fix transaction | nonce 0, gas limit 6,029,964, no calls, self-paid; the page shows the sender signature hash and the committed `new_owner` the proof will bind |
| Prove | 223,047-byte proof in 87 s on the Mac, started from the page through the local server |
| Submit | transaction `0xe4647e374de038b72506933f912cc4ef51d41f2202faccc2df3b5952f15b8c4f`, 223,194 bytes, included in block 1,181, status success, gas used 6,029,964 |
| Stored configuration | `getConfigHash(account)` returns the new configuration hash |
| Old key, EIP-1559 transfer | rejected: "the account's secp256k1 key is retired" |
| Old key, legacy transfer | rejected with the same error, at gas estimation and at submission |
| Follower | has the receipt; block 1,181 is 224,237 bytes |
| L1 | the safe head passed block 1,181 within a few minutes, so the batch carrying the proof was posted and derived |

Gas used equals the gas limit because the devnet bills the declared limit. The page reserves gas for the
largest proof it allows, about 625,000 more than this proof needs.

## What had to change for a recovery transaction to be includable

- **L2 gas limit.** A transaction's data footprint (its size times a scalar of 400) must fit the block gas
  limit. A 223 KB recovery needs about 77 million; the default devnet block limit is 6 million.
- **Batcher data throttle.** With any throttling active the batcher's default per-transaction limit is
  20,000 bytes.
- **Transaction pool size limit.** The node exempts the recovery blob from the pool's 128 KiB limit (in the
  code, not configuration).

## Not exercised here

- A transaction from the recovered account authorized by its new owner. (Covered by a block-level test, not
  on the devnet.)
- The full-mnemonic statement (`hash_id = 2`); only the seed statement was proven.
- Recovery by a person in a visible browser.
