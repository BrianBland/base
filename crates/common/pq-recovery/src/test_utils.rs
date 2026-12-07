//! A real recovery proof and the values it commits to, for tests in the crates
//! that authorize and execute recovery transactions.

use alloy_primitives::{Address, B256, address, b256};

use crate::RecoveryPublicValues;

/// The proof in `testdata/tv1-recovery-proof.bin` (see the crate README for
/// the command that produced it) and what it was produced for.
///
/// The new configuration is `[SALT, 0, 2, owners]` where `owners` are, in
/// ascending address order and each of weight 1, the secp256k1 key whose 32
/// bytes are all [`Self::K1_OWNER_KEY_BYTE`] and the Falcon-512 key
/// `PqSigner::from_seed(Falcon512, [FALCON_OWNER_SEED_BYTE; 32])`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryFixture;

impl RecoveryFixture {
    /// `system || proof bytes`.
    pub const PROOF: &'static [u8] = include_bytes!("../testdata/tv1-recovery-proof.bin");
    /// The account of BIP-32 test vector 1 at `m/0'/1/2'/2/1000000000`.
    pub const ACCOUNT: Address = address!("0x73659c60270d326c06ac204f1a9c63f889a3d14b");
    /// The secp256k1 private key of [`Self::ACCOUNT`].
    pub const ACCOUNT_KEY: B256 =
        b256!("0x471b76e389e528d6de6d816857e012c5455051cad6660850e58372a6c3e6e7c8");
    /// The chain the proof is for.
    pub const CHAIN_ID: u64 = 8453;
    /// The proof is from the BIP-32 seed.
    pub const HASH_ID: u8 = 1;
    /// `config_hash` of the new configuration.
    pub const NEW_OWNER: B256 =
        b256!("0x445936ccf5f1596b0ad31d00f33f3113034b0bc3204bf0a2f75fed89c37b8ad6");
    /// Salt of the new configuration.
    pub const SALT: B256 = B256::repeat_byte(0x5e);
    /// Every byte of the secp256k1 owner's private key.
    pub const K1_OWNER_KEY_BYTE: u8 = 0x71;
    /// Every byte of the Falcon-512 owner's key seed.
    pub const FALCON_OWNER_SEED_BYTE: u8 = 0x72;

    /// The values the proof commits to.
    pub const fn public_values() -> RecoveryPublicValues {
        RecoveryPublicValues {
            account: Self::ACCOUNT,
            new_owner: Self::NEW_OWNER,
            chain_id: Self::CHAIN_ID,
            hash_id: Self::HASH_ID,
        }
    }
}
