# base-common-pq

Post-quantum (PQ) signature schemes accepted by Base: FN-DSA-512 (Falcon-512) and leanSPHINCS. This crate is
the single API the rest of the node uses to verify PQ signatures, derive PQ account addresses, and sign with a
local PQ key.

## Schemes

| [`PqScheme`] | Implementation | Authenticator / precompile | Wire id | Public key | Signature | Message |
|---|---|---|---|---|---|---|
| `Falcon512` | [`fn-dsa`] 0.4, `logn = 9` | `0x0000000000000000000000000000000000000201` | `0x01` | 897 bytes | 666 bytes | 32 bytes |
| `LeanSphincs` | [`lean_sphincs`] at leanVM rev `b813e679` | `0x0000000000000000000000000000000000000202` | `0x02` | 32 bytes | 7740 bytes | 32 bytes |

- FN-DSA signs the 32-byte message as raw data: no context string (`DOMAIN_NONE`) and the raw hash identifier
  (`HASH_ID_RAW`). Signatures use the crate's fixed-size 666-byte format.
- leanSPHINCS uses the upstream `key_gen`, `sign`, and `verify` unchanged.

## Contract

- [`PqScheme::verify`] returns `true` only if the public key and signature have exactly the scheme's lengths
  and the signature verifies for the message. It never panics, whatever the input.
- [`PqScheme::address`] is `keccak256(authenticator || public_key)[12..]`. The authenticator is part of the
  preimage, so the same key bytes give a different address under each scheme.
- [`PqScheme::authenticator`] / [`PqScheme::from_authenticator`] and [`PqScheme::id`] /
  [`PqScheme::from_id`] round-trip; unknown values map to `None`.
- [`PqSigner::from_seed`] is deterministic: the same scheme and seed give the same key pair.
  - leanSPHINCS uses the seed as its 32-byte secret key (`SK.seed`).
  - FN-DSA feeds `SHAKE256("base-pq/falcon512/keygen" || seed)` to key generation as its random source.
- [`PqSigner::sign`] is deterministic per key and message. leanSPHINCS signing is deterministic upstream; FN-DSA
  draws its signing randomness from `SHAKE256("base-pq/falcon512/sign" || signing_key || message)`, so each
  message gets its own nonce and repeating a message repeats the signature.
- [`PqSigner`] never prints its secret material: its `Debug` output shows only the scheme and address.

## Features

Verification, address derivation, and the `const fn` selectors build without default features (`no_std`).
[`PqSigner`] (key generation and signing) requires the default `std` feature.

## Benchmarks

`cargo bench -p base-common-pq --bench pq_signatures` compares key generation, signing, and verification for
both schemes against secp256k1 signing and recovery (`alloy_consensus::crypto::secp256k1::recover_signer`, the
call Base transactions use), plus the keccak address derivation.

[`fn-dsa`]: https://crates.io/crates/fn-dsa
[`lean_sphincs`]: https://github.com/leanEthereum/leanVM/tree/b813e6792f81be77b6b6bef8baae539a0426fe48/crates/lean_sphincs
