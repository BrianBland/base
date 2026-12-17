# base-common-pq

Alternative signature schemes accepted by Base besides secp256k1: the post-quantum (PQ) schemes FN-DSA-512
(Falcon-512), leanSPHINCS, ML-DSA-44/65/87 (FIPS 204), SLH-DSA-SHA2-128s/f and SLH-DSA-SHAKE-128s/f
(FIPS 205) and FAEST-128s/f, and classical P-521 ECDSA, which is **not** post-quantum. This crate is the single API the rest of the node uses to verify these signatures, derive their
account addresses, and sign with a local key.

## Schemes

| [`PqScheme`] | Implementation | Authenticator / precompile | Wire id | Public key | Signature | Message |
|---|---|---|---|---|---|---|
| `Falcon512` | [`fn-dsa`] 0.4, `logn = 9` | `0x0000000000000000000000000000000000000201` | `0x01` | 897 bytes | 666 bytes | 32 bytes |
| `LeanSphincs` | [`lean_sphincs`] at leanVM rev `b813e679` | `0x0000000000000000000000000000000000000202` | `0x02` | 32 bytes | 7740 bytes | 32 bytes |
| `SlhDsaSha2128s` | `slh-dsa` 0.2 | `0x0000000000000000000000000000000000000203` | `0x03` | 32 bytes | 7856 bytes | 32 bytes |
| `P521` | [`p521`] 0.13 (signing; verification on `no_std` and wasm), `aws-lc-rs` 1.19.0 (verification on native `std`) | `0x0000000000000000000000000000000000000205` | `0x05` | 67 bytes | 132 bytes | 32 bytes |
| `MlDsa44` | `fips204` 0.5 (signing; verification on `no_std` and wasm), `aws-lc-rs` 1.19.0 (verification on native `std`) | `0x0000000000000000000000000000000000000206` | `0x06` | 1312 bytes | 2420 bytes | 32 bytes |
| `MlDsa65` | same | `0x0000000000000000000000000000000000000207` | `0x07` | 1952 bytes | 3309 bytes | 32 bytes |
| `MlDsa87` | same | `0x0000000000000000000000000000000000000208` | `0x08` | 2592 bytes | 4627 bytes | 32 bytes |
| `SlhDsaSha2128f` | `slh-dsa` 0.2 | `0x0000000000000000000000000000000000000209` | `0x09` | 32 bytes | 17088 bytes | 32 bytes |
| `SlhDsaShake128s` | `slh-dsa` 0.2 | `0x000000000000000000000000000000000000020a` | `0x0a` | 32 bytes | 7856 bytes | 32 bytes |
| `SlhDsaShake128f` | `slh-dsa` 0.2 | `0x000000000000000000000000000000000000020b` | `0x0b` | 32 bytes | 17088 bytes | 32 bytes |
| `Faest128s` | `commonware-cryptography-faest` (FAEST v3) at monorepo rev `4c4c75f7` | `0x000000000000000000000000000000000000020c` | `0x0c` | 32 bytes | 4066 bytes | 32 bytes |
| `Faest128f` | same | `0x000000000000000000000000000000000000020d` | `0x0d` | 32 bytes | 5170 bytes | 32 bytes |

- FN-DSA signs the 32-byte message as raw data: no context string (`DOMAIN_NONE`) and the raw hash identifier
  (`HASH_ID_RAW`). Signatures use the crate's fixed-size 666-byte format.
- leanSPHINCS uses the upstream `key_gen`, `sign`, and `verify` unchanged.
- Every SLH-DSA set is pure (non-prehash) FIPS 205 SLH-DSA with an empty context, verified and signed with
  `slh-dsa` 0.2; the `mach205` feature signs with `mach205` instead (byte-identical).
  [`PqSigner::from_seed_with_threads`] additionally signs on a persistent `mach205` thread pool with the top
  hypertree layers cached, for keys that sign each block or handshake. Tests cross-check both against
  `fips205` 0.5 and `slh-dsa`.
- ML-DSA is pure FIPS 204 ML-DSA with an empty context. Native `std` builds verify with `aws-lc-rs` and
  every other build with `fips204`; tests compare the two on NIST ACVP vectors and on mutated signatures.
- FAEST is FAEST v3 under Base's FAEST profile: every FAEST signature (transactions, verify precompiles,
  epoch-root certificates) is Commonware's deterministic signature over
  `union_unique("", message) = 0x00 || message` ([`PqScheme::FAEST_NAMESPACE`]), Commonware's message
  encoding with an empty namespace. FAEST has no standard message encoding and no external signers, so Base adopts
  Commonware's. Tests check key expansion against Commonware's FAEST v3 known answers.
- P-521 is ECDSA with SHA-512 over the 32-byte message. The public key is a 67-byte SEC1 compressed point and
  the signature is fixed-size `r || s`. A signature with `s > n / 2` is invalid (only the low-`s` form of a
  signature verifies), so a third party cannot derive a second valid signature from a valid one.
- Identifier `0x04` and address `0x…0204` are reserved for SHRINCS, which is not supported (see
  `docs/pq/SPEC.md`, section 9).
- Every scheme but FAEST and P-521 may sign unsafe blocks directly ([`PqScheme::signs_blocks`]). Every
  post-quantum scheme, including FAEST, may certify an epoch tree ([`PqScheme::certifies_epochs`]).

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
  - SLH-DSA feeds `SHAKE256("base-pq/<set>/keygen" || seed)` (`<set>` is `slh-dsa-sha2-128s`,
    `slh-dsa-sha2-128f`, `slh-dsa-shake-128s` or `slh-dsa-shake-128f`) to key generation, which draws
    `SK.seed`, `SK.prf` and `PK.seed` from it.
  - ML-DSA takes its 32-byte key generation seed `ξ` from `SHAKE256("base-pq/ml-dsa-<44|65|87>/keygen" ||
    seed)`.
  - FAEST draws its 16-byte AES key (redrawn while its first byte's two low bits are set) and then its
    16-byte AES input from `SHAKE256("base-pq/faest-128<s|f>/keygen" || seed)`; the secret key is
    `owf_input || owf_key`, the public key `owf_input || AES-128(owf_key, owf_input)`.
  - P-521 draws its secret scalar from `SHAKE256("base-pq/p521/keygen" || seed)`.
- [`PqSigner::sign`] is deterministic per key and message. leanSPHINCS signing is deterministic upstream, and
  SLH-DSA, ML-DSA and FAEST use their deterministic (not hedged) variants. FN-DSA draws its signing randomness from
  `SHAKE256("base-pq/falcon512/sign" || signing_key || message)` and P-521 its nonce from
  `SHAKE256("base-pq/p521/sign" || secret_scalar || message)`, so each message gets its own nonce and repeating
  a message repeats the signature. P-521 signatures are normalized to low `s`.
- [`PqSigner::sign_namespaced`] (native `std` only) signs `union_unique(namespace, message)`, the varint
  length of `namespace`, `namespace`, then `message`, as a pure, empty-context signature that Commonware's
  verifiers accept, for ML-DSA, FN-DSA and the SLH-DSA-128 sets. ML-DSA and FN-DSA sign with Commonware,
  whose keys are the same `ξ` and the 32-byte seed FN-DSA key generation draws from its random source, so
  they have the same public keys as above; SLH-DSA signs those bytes with `mach205` or `slh-dsa`.
  [`PqScheme::verify_namespaced`] verifies them with Commonware.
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

## Epoch signing

[`EpochXmss`], [`EpochCertificate`] and [`EpochSignature`] implement certified ephemeral XMSS epoch trees
(`docs/pq/SPEC.md`, section 7.1): a long-term key signs one certificate per epoch, and each message is signed
by a one-time leaf of an in-memory SHA-256 tree, costing hashes only.

- [`EpochXmss::new`] builds the height-10 tree (1,024 WOTS+ leaves, 67 chains of `W = 16`, `N = 32`) from a
  secret seed and a public seed. Node hashes take the children's level (`0..10`, leaves at 0) and the parent's
  index within the level above.
- [`EpochCertificate::digest`] takes the certification domain, so block signing
  ([`EpochCertificate::BLOCK_DOMAIN`]) and p2p identities ([`EpochCertificate::P2P_DOMAIN`]) share the
  primitive without cross-domain replay. [`EpochCertificate::fingerprint`] identifies a verified certificate in
  a cache.
- [`EpochSignature::encode`] / [`EpochSignature::decode`] are the wire format after the `0x10` tag;
  [`EpochSignature::decode`] splits at the root scheme's exact lengths and verifies nothing.
- Verification, cheapest first: [`EpochSignature::is_within_bounds`] (leaf below 1,024 and a validity window of
  at most 7,200 seconds covering the timestamp), [`EpochCertificate::verify`] (one root-scheme verification,
  cacheable per certificate), then [`EpochSignature::verify_leaf`] (WOTS+ chains and the Merkle path).
  [`EpochSignature::verify`] runs all three.
- [`CertifiedEpoch`] (native `std` only) draws both seeds from the OS random source through `aws-lc-rs`, never
  persists them, and claims each leaf with an atomic fetch-add before signing, failing closed past the last
  leaf. [`RotatingEpochSigner`] builds the next epoch on a background thread once 512 leaves are claimed or
  within 60 seconds of `valid_until`, and swaps it in; its certificates are valid from 60 seconds before they
  are built for 7,200 seconds. [`RotatingEpochSigner::sign_renewing`] instead rebuilds an expired epoch on the
  calling thread, for signers that may sit idle past the validity window.

## Consensus p2p identity and transport primitives

[`PqPeerIdentity`], [`PqPeerBundle`], [`MlKem768`] and [`PqFrameCipher`] (native `std` only) are the
cryptography of the `/base/pq-transport/2` connection upgrade (`docs/pq/SPEC.md`, section 7.2), which
`base-consensus-gossip` runs over libp2p:

- [`PqPeerIdentity::new`] wraps a root key that either signs each handshake directly (any scheme that
  [`PqScheme::signs_blocks`]) or, with `epoch`, certifies epoch trees (any post-quantum scheme); `None`
  otherwise. [`PqPeerIdentity::from_seed`] derives the root key first. Its `PqNodeId` is
  `keccak256("base:p2p-node-id:v1" || scheme_id || root_pk)` ([`PqPeerIdentity::node_id_of`]).
- [`PqPeerIdentity::sign_bundle`] returns `scheme_id || root_pk || sig` for a direct identity (for
  Falcon-512, `0x01 || root_pk(897) || sig(666)`), and `0x10 || EpochSignature::encode(..)` for an epoch
  identity, whose root certifies [`RotatingEpochSigner`] epochs under [`EpochCertificate::P2P_DOMAIN`], so a
  handshake costs one leaf signature instead of a slow root signature. An epoch that expired while the node was idle is
  rebuilt synchronously before signing. Under ML-DSA, FN-DSA and the SLH-DSA-128 sets
  ([`PqPeerIdentity::signs_namespaced`]) a direct `sig` covers
  `union_unique("base:pq-transport:v2", message)` ([`PqPeerIdentity::SIGNATURE_NAMESPACE`]) and is verified
  with Commonware; a leanSPHINCS direct `sig` covers the raw message.
- [`PqLeafRateLimit`] is a token bucket (burst 32, 8 per second) that the responder spends one token of per
  epoch-signed handshake, so a connection flood cannot claim leaves faster than the next epoch is built.
- [`PqPeerBundle::decode`] splits a bundle at its exact lengths; [`PqPeerBundle::node_id`] is the claimed
  identity, authentic only once [`PqPeerBundle::verify`] holds (an epoch bundle also needs its certificate
  for the chain id and covering the current time).
- [`MlKem768`] wraps Commonware's aws-lc-backed ML-KEM-768 (encapsulation key 1,184 bytes, ciphertext 1,088
  bytes, shared secret 32 bytes), with randomness from the OS; a decapsulation key never leaves memory and
  decapsulates one ciphertext. A test checks interoperability with `aws-lc-rs` ML-KEM-768 in both directions.
- [`PqFrameCipher::derive_pair`] derives the `i2r` and `r2i` `ChaCha20-Poly1305` keys and 4-byte IV prefixes
  with `HKDF-SHA256(salt = th, ikm = shared_secret)`. Each direction numbers its frames from zero in the
  nonce `iv_prefix || seq(8 BE)`, so a dropped, replayed, reordered or reflected frame fails to open, and it
  refuses to seal or open once `seq` would reach `u64::MAX`.

## Features

Verification, address derivation, and the `const fn` selectors build without default features (`no_std`).
[`PqSigner`] (key generation and signing) requires the default `std` feature, and [`CertifiedEpoch`],
[`RotatingEpochSigner`] and the consensus p2p primitives also a native (non-WebAssembly) target.

## Benchmarks

`cargo bench -p base-common-pq --bench pq_signatures` compares key generation, signing, and verification for
every scheme against secp256k1 signing and recovery (`alloy_consensus::crypto::secp256k1::recover_signer`, the
call Base transactions use), plus the keccak address derivation, and epoch tree building, signing, and
verification with and without a cached certificate, and ML-KEM-768 key generation, encapsulation and
decapsulation (`ml_kem_768/*`).

[`fn-dsa`]: https://crates.io/crates/fn-dsa
[`p521`]: https://crates.io/crates/p521
[`lean_sphincs`]: https://github.com/leanEthereum/leanVM/tree/b813e6792f81be77b6b6bef8baae539a0426fe48/crates/lean_sphincs
