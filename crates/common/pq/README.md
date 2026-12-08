# base-common-pq

Alternative signature schemes accepted by Base besides secp256k1: the post-quantum (PQ) schemes FN-DSA-512
(Falcon-512), leanSPHINCS and SLH-DSA-SHA2-128s (FIPS 205), and classical P-521 ECDSA, which is **not**
post-quantum. This crate is the single API the rest of the node uses to verify these signatures, derive their
account addresses, and sign with a local key.

## Schemes

| [`PqScheme`] | Implementation | Authenticator / precompile | Wire id | Public key | Signature | Message |
|---|---|---|---|---|---|---|
| `Falcon512` | [`fn-dsa`] 0.4, `logn = 9` | `0x0000000000000000000000000000000000000201` | `0x01` | 897 bytes | 666 bytes | 32 bytes |
| `LeanSphincs` | [`lean_sphincs`] at leanVM rev `b813e679` | `0x0000000000000000000000000000000000000202` | `0x02` | 32 bytes | 7740 bytes | 32 bytes |
| `SlhDsaSha2128s` | [`fips205`] 0.5 | `0x0000000000000000000000000000000000000203` | `0x03` | 32 bytes | 7856 bytes | 32 bytes |
| `P521` | [`p521`] 0.13 (signing; verification on `no_std` and wasm), `aws-lc-rs` 1.17.3 (verification on native `std`) | `0x0000000000000000000000000000000000000205` | `0x05` | 67 bytes | 132 bytes | 32 bytes |

- FN-DSA signs the 32-byte message as raw data: no context string (`DOMAIN_NONE`) and the raw hash identifier
  (`HASH_ID_RAW`). Signatures use the crate's fixed-size 666-byte format.
- leanSPHINCS uses the upstream `key_gen`, `sign`, and `verify` unchanged.
- SLH-DSA-SHA2-128s is pure (non-prehash) FIPS 205 SLH-DSA with an empty context. `fips205` builds `no_std`
  and adds no crate besides itself (`sha2` 0.10, `sha3` 0.10, `rand_core` 0.6 and `zeroize` were already in
  the workspace); the `RustCrypto` `slh-dsa` 0.2 crate depends on the newer `digest` 0.11 / `signature` 3 / `pkcs8` 0.11
  stack and `shake`.
- P-521 is ECDSA with SHA-512 over the 32-byte message. The public key is a 67-byte SEC1 compressed point and
  the signature is fixed-size `r || s`. A signature with `s > n / 2` is invalid (only the low-`s` form of a
  signature verifies), so a third party cannot derive a second valid signature from a valid one.
- Identifier `0x04` and address `0x…0204` are reserved for SHRINCS, which is not supported (see
  `docs/pq/SPEC.md`, section 9).
- Only Falcon-512 and leanSPHINCS sign unsafe blocks ([`PqScheme::signs_blocks`]).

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
  - SLH-DSA feeds `SHAKE256("base-pq/slh-dsa-sha2-128s/keygen" || seed)` to key generation, which draws
    `SK.seed`, `SK.prf` and `PK.seed` from it.
  - P-521 draws its secret scalar from `SHAKE256("base-pq/p521/keygen" || seed)`.
- [`PqSigner::sign`] is deterministic per key and message. leanSPHINCS signing is deterministic upstream, and
  SLH-DSA uses the deterministic (not hedged) variant of FIPS 205. FN-DSA draws its signing randomness from
  `SHAKE256("base-pq/falcon512/sign" || signing_key || message)` and P-521 its nonce from
  `SHAKE256("base-pq/p521/sign" || secret_scalar || message)`, so each message gets its own nonce and repeating
  a message repeats the signature. P-521 signatures are normalized to low `s`.
- [`PqSigner`] never prints its secret material: its `Debug` output shows only the scheme and address.

## Public key registry

[`PqKeyRegistry`] holds the shared definitions of the Falcon-512 public key registry (`docs/pq/SPEC.md`,
section 3, "Registered public keys"), which lets an account's auth blobs omit its 897-byte key:

- the registry precompile address `0x813000000000000000000000000000000000aa05`;
- [`PqKeyRegistry::entry_address`], `keccak256("base:pq-key-registry:v1" || account)[12..]`, whose code is the
  account's entry;
- [`PqKeyRegistry::entry_code`] / [`PqKeyRegistry::decode_entry`]: the entry `0xFE || scheme_id || public_key`
  (899 bytes for Falcon-512), and `None` for any code that is not an entry;
- the gas constants `KEY_LOAD_COST` (2,700, charged intrinsically for a key-omitted auth blob),
  `KEY_REGISTER_BASE` (25,000) and `KEY_REGISTER_BYTE` (200) for a new entry.

## Features

Verification, address derivation, and the `const fn` selectors build without default features (`no_std`).
[`PqSigner`] (key generation and signing) requires the default `std` feature.

## Benchmarks

`cargo bench -p base-common-pq --bench pq_signatures` compares key generation, signing, and verification for
every scheme against secp256k1 signing and recovery (`alloy_consensus::crypto::secp256k1::recover_signer`, the
call Base transactions use), plus the keccak address derivation.

[`fn-dsa`]: https://crates.io/crates/fn-dsa
[`fips205`]: https://crates.io/crates/fips205
[`p521`]: https://crates.io/crates/p521
[`lean_sphincs`]: https://github.com/leanEthereum/leanVM/tree/b813e6792f81be77b6b6bef8baae539a0426fe48/crates/lean_sphincs
