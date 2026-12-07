//! The seed-recovery statement, shared by the zkVM guest and the native host.
//!
//! A proof shows knowledge of a private secret and a BIP-32 derivation path such that the key
//! derived from them controls `account`, i.e. `keccak256(x || y)[12..] == account` for the
//! derived public key `(x, y)`. The proof commits exactly [`PUBLIC_VALUES_LEN`] bytes:
//!
//! | offset | length | field       | encoding                                   |
//! |--------|--------|-------------|--------------------------------------------|
//! | 0      | 20     | `account`   | raw address bytes                          |
//! | 20     | 32     | `new_owner` | raw bytes (commitment to the new rule)     |
//! | 52     | 8      | `chain_id`  | big-endian `u64`                           |
//! | 60     | 1      | `hash_id`   | [`HashId`] discriminant                    |
//!
//! Derivations, selected by `hash_id`:
//! - [`HashId::Bip32Seed`] (1): the secret is a BIP-32 seed of 16 to 64 bytes.
//! - [`HashId::Bip39Mnemonic`] (2): the secret is a BIP-39 mnemonic sentence and passphrase, both
//!   already NFKD-normalised; the seed is `PBKDF2-HMAC-SHA512(mnemonic, "mnemonic" || passphrase,
//!   2048, 64)`.
//!
//! From the seed, the master key is `HMAC-SHA512("Bitcoin seed", seed)` and each path index is
//! applied with BIP-32 `CKDpriv`, hardened or not. A path holds at most [`MAX_PATH_LEN`] indices.
//! An `IL >= n` or a zero key at any level makes the statement unprovable, where BIP-32 would
//! skip to the next index.
#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use hmac::{Hmac, Mac};
use k256::{
    elliptic_curve::{ff::PrimeField, sec1::ToEncodedPoint},
    ProjectivePoint, Scalar,
};
use serde::{Deserialize, Serialize};
use sha2::Sha512;
use tiny_keccak::{Hasher, Keccak};

/// Length of the committed public values.
pub const PUBLIC_VALUES_LEN: usize = 61;
/// Maximum number of derivation path indices.
pub const MAX_PATH_LEN: usize = 10;
/// Accepted BIP-32 seed lengths, in bytes.
pub const SEED_LEN_RANGE: core::ops::RangeInclusive<usize> = 16..=64;
/// First hardened BIP-32 child index.
pub const HARDENED: u32 = 1 << 31;

const BIP39_ITERATIONS: u32 = 2048;
const BIP39_SALT_PREFIX: &[u8] = b"mnemonic";
const BIP32_MASTER_HMAC_KEY: &[u8] = b"Bitcoin seed";

/// Which derivation from secret to key was proven.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum HashId {
    /// The secret is the BIP-32 seed.
    Bip32Seed = 1,
    /// The secret is a BIP-39 mnemonic and passphrase.
    Bip39Mnemonic = 2,
}

impl TryFrom<u8> for HashId {
    type Error = StatementError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Bip32Seed),
            2 => Ok(Self::Bip39Mnemonic),
            _ => Err(StatementError::UnknownHashId(value)),
        }
    }
}

/// The values a proof commits to and a verifier checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicValues {
    /// The address being recovered.
    pub account: [u8; 20],
    /// Commitment to the validation rule that takes over the account.
    pub new_owner: [u8; 32],
    /// Chain the recovery is valid on.
    pub chain_id: u64,
    /// Derivation that was proven.
    pub hash_id: HashId,
}

impl PublicValues {
    /// Encodes the values in the layout given in the crate documentation.
    pub fn to_bytes(&self) -> [u8; PUBLIC_VALUES_LEN] {
        let mut out = [0u8; PUBLIC_VALUES_LEN];
        out[..20].copy_from_slice(&self.account);
        out[20..52].copy_from_slice(&self.new_owner);
        out[52..60].copy_from_slice(&self.chain_id.to_be_bytes());
        out[60] = self.hash_id as u8;
        out
    }

    /// Decodes the layout given in the crate documentation.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, StatementError> {
        let bytes: &[u8; PUBLIC_VALUES_LEN] =
            bytes.try_into().map_err(|_| StatementError::PublicValuesLength(bytes.len()))?;
        let mut account = [0u8; 20];
        account.copy_from_slice(&bytes[..20]);
        let mut new_owner = [0u8; 32];
        new_owner.copy_from_slice(&bytes[20..52]);
        let mut chain_id = [0u8; 8];
        chain_id.copy_from_slice(&bytes[52..60]);
        Ok(Self {
            account,
            new_owner,
            chain_id: u64::from_be_bytes(chain_id),
            hash_id: HashId::try_from(bytes[60])?,
        })
    }
}

/// The private secret a derivation starts from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Secret {
    /// A BIP-32 seed.
    Seed(Vec<u8>),
    /// A BIP-39 mnemonic sentence and passphrase, both NFKD-normalised UTF-8.
    Mnemonic {
        /// The mnemonic sentence.
        sentence: Vec<u8>,
        /// The optional passphrase, empty if unused.
        passphrase: Vec<u8>,
    },
}

impl Secret {
    /// The derivation this secret belongs to.
    pub fn hash_id(&self) -> HashId {
        match self {
            Self::Seed(_) => HashId::Bip32Seed,
            Self::Mnemonic { .. } => HashId::Bip39Mnemonic,
        }
    }
}

/// The private witness: a secret and the BIP-32 path from its master key to the account key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Witness {
    /// The secret the seed comes from.
    pub secret: Secret,
    /// BIP-32 child indices; indices at or above [`HARDENED`] are hardened.
    pub path: Vec<u32>,
}

/// Everything the guest reads: the claimed public values and the witness for them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementInput {
    /// The values to commit if the witness satisfies them.
    pub public: PublicValues,
    /// The private witness.
    pub witness: Witness,
}

/// Why a witness does not satisfy the statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatementError {
    /// The public `hash_id` byte names no derivation.
    UnknownHashId(u8),
    /// The public values are not [`PUBLIC_VALUES_LEN`] bytes long.
    PublicValuesLength(usize),
    /// The secret's kind does not match the public `hash_id`.
    HashIdMismatch,
    /// The seed length is outside [`SEED_LEN_RANGE`].
    SeedLength(usize),
    /// The path has more than [`MAX_PATH_LEN`] indices.
    PathTooLong(usize),
    /// `IL >= n` or a zero key at the given path depth (0 is the master key).
    InvalidKey { depth: usize },
    /// The derived key controls a different address.
    AddressMismatch,
}

/// A BIP-32 extended private key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtendedPrivateKey {
    /// The private key, nonzero and below the group order.
    pub key: Scalar,
    /// The chain code.
    pub chain_code: [u8; 32],
}

impl ExtendedPrivateKey {
    /// Derives the master key from a seed (BIP-32 "Master key generation").
    pub fn master(seed: &[u8]) -> Result<Self, StatementError> {
        Self::from_hmac(BIP32_MASTER_HMAC_KEY, &[seed], |il| {
            nonzero_scalar(il).ok_or(StatementError::InvalidKey { depth: 0 })
        })
    }

    /// Derives child `index` (BIP-32 `CKDpriv`); `depth` is the child's depth, for errors.
    pub fn child(&self, index: u32, depth: usize) -> Result<Self, StatementError> {
        let index_bytes = index.to_be_bytes();
        let invalid = StatementError::InvalidKey { depth };
        let tweak = |il: &[u8; 32]| {
            let il = Option::<Scalar>::from(Scalar::from_repr((*il).into())).ok_or(invalid)?;
            let key = il + self.key;
            if bool::from(key.is_zero()) {
                return Err(invalid);
            }
            Ok(key)
        };
        if index >= HARDENED {
            let key_bytes: [u8; 32] = self.key.to_repr().into();
            Self::from_hmac(&self.chain_code, &[&[0u8], &key_bytes, &index_bytes], tweak)
        } else {
            let public = (ProjectivePoint::GENERATOR * self.key).to_affine().to_encoded_point(true);
            Self::from_hmac(&self.chain_code, &[public.as_bytes(), &index_bytes], tweak)
        }
    }

    /// Derives the key at `path` below this one.
    pub fn derive_path(&self, path: &[u32]) -> Result<Self, StatementError> {
        path.iter()
            .enumerate()
            .try_fold(self.clone(), |parent, (i, &index)| parent.child(index, i + 1))
    }

    fn from_hmac(
        hmac_key: &[u8],
        message: &[&[u8]],
        key_from_il: impl FnOnce(&[u8; 32]) -> Result<Scalar, StatementError>,
    ) -> Result<Self, StatementError> {
        let mut mac =
            Hmac::<Sha512>::new_from_slice(hmac_key).expect("HMAC accepts any key length");
        for part in message {
            mac.update(part);
        }
        let i = mac.finalize().into_bytes();
        let (il, ir) = i.split_at(32);
        Ok(Self {
            key: key_from_il(il.try_into().expect("IL is 32 bytes"))?,
            chain_code: ir.try_into().expect("IR is 32 bytes"),
        })
    }
}

fn nonzero_scalar(bytes: &[u8; 32]) -> Option<Scalar> {
    Option::<Scalar>::from(Scalar::from_repr((*bytes).into())).filter(|s| !bool::from(s.is_zero()))
}

/// BIP-39 seed from an NFKD-normalised mnemonic sentence and passphrase.
pub fn bip39_seed(sentence: &[u8], passphrase: &[u8]) -> [u8; 64] {
    let mut salt = Vec::with_capacity(BIP39_SALT_PREFIX.len() + passphrase.len());
    salt.extend_from_slice(BIP39_SALT_PREFIX);
    salt.extend_from_slice(passphrase);
    let mut seed = [0u8; 64];
    pbkdf2::pbkdf2_hmac::<Sha512>(sentence, &salt, BIP39_ITERATIONS, &mut seed);
    seed
}

/// Ethereum address of a private key: `keccak256(x || y)[12..]`.
pub fn address(key: &Scalar) -> [u8; 20] {
    let point = (ProjectivePoint::GENERATOR * key).to_affine().to_encoded_point(false);
    let mut hasher = Keccak::v256();
    hasher.update(&point.as_bytes()[1..]);
    let mut digest = [0u8; 32];
    hasher.finalize(&mut digest);
    let mut out = [0u8; 20];
    out.copy_from_slice(&digest[12..]);
    out
}

/// Derives the account key from a witness.
pub fn derive_key(witness: &Witness) -> Result<ExtendedPrivateKey, StatementError> {
    if witness.path.len() > MAX_PATH_LEN {
        return Err(StatementError::PathTooLong(witness.path.len()));
    }
    let master = match &witness.secret {
        Secret::Seed(seed) => {
            if !SEED_LEN_RANGE.contains(&seed.len()) {
                return Err(StatementError::SeedLength(seed.len()));
            }
            ExtendedPrivateKey::master(seed)?
        }
        Secret::Mnemonic { sentence, passphrase } => {
            ExtendedPrivateKey::master(&bip39_seed(sentence, passphrase))?
        }
    };
    master.derive_path(&witness.path)
}

/// Checks the statement and returns the public values to commit.
pub fn prove_statement(input: &StatementInput) -> Result<[u8; PUBLIC_VALUES_LEN], StatementError> {
    if input.witness.secret.hash_id() != input.public.hash_id {
        return Err(StatementError::HashIdMismatch);
    }
    let key = derive_key(&input.witness)?;
    if address(&key.key) != input.public.account {
        return Err(StatementError::AddressMismatch);
    }
    Ok(input.public.to_bytes())
}

/// The test vectors the prototype proves.
pub mod vectors {
    use super::*;
    use alloc::vec;
    use hex_literal::hex;

    const H: u32 = HARDENED;
    /// BIP-32 test vector 1 seed.
    pub const TV1_SEED: [u8; 16] = hex!("000102030405060708090a0b0c0d0e0f");
    /// BIP-32 test vector 1 chain m/0H/1/2H/2/1000000000.
    pub const TV1_PATH: [u32; 5] = [H, 1, 2 | H, 2, 1_000_000_000];
    /// Address of the key at [`TV1_PATH`].
    pub const TV1_ADDRESS: [u8; 20] = hex!("73659c60270d326c06ac204f1a9c63f889a3d14b");
    /// The standard development mnemonic.
    pub const DEV_MNEMONIC: &[u8] = b"test test test test test test test test test test test junk";
    /// The first Ethereum account path, m/44H/60H/0H/0/0.
    pub const DEV_PATH: [u32; 5] = [44 | H, 60 | H, H, 0, 0];
    /// Address of [`DEV_MNEMONIC`] at [`DEV_PATH`].
    pub const DEV_ADDRESS: [u8; 20] = hex!("f39Fd6e51aad88F6F4ce6aB8827279cffFb92266");
    /// Chain id used by both vectors (Base mainnet).
    pub const CHAIN_ID: u64 = 8453;

    /// `hash_id = 1`: BIP-32 test vector 1 from its seed.
    pub fn bip32_seed() -> StatementInput {
        StatementInput {
            public: PublicValues {
                account: TV1_ADDRESS,
                new_owner: [0x11; 32],
                chain_id: CHAIN_ID,
                hash_id: HashId::Bip32Seed,
            },
            witness: Witness { secret: Secret::Seed(TV1_SEED.to_vec()), path: TV1_PATH.to_vec() },
        }
    }

    /// `hash_id = 2`: the development mnemonic, no passphrase.
    pub fn bip39_mnemonic() -> StatementInput {
        StatementInput {
            public: PublicValues {
                account: DEV_ADDRESS,
                new_owner: [0x22; 32],
                chain_id: CHAIN_ID,
                hash_id: HashId::Bip39Mnemonic,
            },
            witness: Witness {
                secret: Secret::Mnemonic { sentence: DEV_MNEMONIC.to_vec(), passphrase: vec![] },
                path: DEV_PATH.to_vec(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::vectors::*;
    use super::*;
    use alloc::vec;
    use hex_literal::hex;

    fn tv1_input() -> StatementInput {
        bip32_seed()
    }

    fn dev_input() -> StatementInput {
        bip39_mnemonic()
    }

    /// BIP-32 test vector 1, every level of chain m/0H/1/2H/2/1000000000.
    #[test]
    fn bip32_test_vector_1() {
        let levels: [([u8; 32], [u8; 32]); 6] = [
            (
                hex!("e8f32e723decf4051aefac8e2c93c9c5b214313817cdb01a1494b917c8436b35"),
                hex!("873dff81c02f525623fd1fe5167eac3a55a049de3d314bb42ee227ffed37d508"),
            ),
            (
                hex!("edb2e14f9ee77d26dd93b4ecede8d16ed408ce149b6cd80b0715a2d911a0afea"),
                hex!("47fdacbd0f1097043b78c63c20c34ef4ed9a111d980047ad16282c7ae6236141"),
            ),
            (
                hex!("3c6cb8d0f6a264c91ea8b5030fadaa8e538b020f0a387421a12de9319dc93368"),
                hex!("2a7857631386ba23dacac34180dd1983734e444fdbf774041578e9b6adb37c19"),
            ),
            (
                hex!("cbce0d719ecf7431d88e6a89fa1483e02e35092af60c042b1df2ff59fa424dca"),
                hex!("04466b9cc8e161e966409ca52986c584f07e9dc81f735db683c3ff6ec7b1503f"),
            ),
            (
                hex!("0f479245fb19a38a1954c5c7c0ebab2f9bdfd96a17563ef28a6a4b1a2a764ef4"),
                hex!("cfb71883f01676f587d023cc53a35bc7f88f724b1f8c2892ac1275ac822a3edd"),
            ),
            (
                hex!("471b76e389e528d6de6d816857e012c5455051cad6660850e58372a6c3e6e7c8"),
                hex!("c783e67b921d2beb8f6b389cc646d7263b4145701dadd2161548a8b078e65e9e"),
            ),
        ];
        let master = ExtendedPrivateKey::master(&TV1_SEED).unwrap();
        for (depth, (key, chain_code)) in levels.iter().enumerate() {
            let derived = master.derive_path(&TV1_PATH[..depth]).unwrap();
            assert_eq!(<[u8; 32]>::from(derived.key.to_repr()), *key, "key at depth {depth}");
            assert_eq!(derived.chain_code, *chain_code, "chain code at depth {depth}");
        }
    }

    #[test]
    fn dev_mnemonic_controls_hardhat_account_zero() {
        let key = derive_key(&dev_input().witness).unwrap();
        assert_eq!(
            <[u8; 32]>::from(key.key.to_repr()),
            hex!("ac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80")
        );
        assert_eq!(address(&key.key), DEV_ADDRESS);
    }

    #[test]
    fn valid_witnesses_commit_their_public_values() {
        for input in [tv1_input(), dev_input()] {
            assert_eq!(prove_statement(&input), Ok(input.public.to_bytes()));
        }
    }

    #[test]
    fn public_values_layout_round_trips() {
        let public = tv1_input().public;
        let bytes = public.to_bytes();
        assert_eq!(&bytes[..20], &TV1_ADDRESS);
        assert_eq!(&bytes[20..52], &[0x11; 32]);
        assert_eq!(&bytes[52..60], &8453u64.to_be_bytes());
        assert_eq!(bytes[60], 1);
        assert_eq!(PublicValues::from_bytes(&bytes), Ok(public));
        assert_eq!(
            PublicValues::from_bytes(&bytes[..60]),
            Err(StatementError::PublicValuesLength(60))
        );
    }

    #[test]
    fn wrong_witnesses_are_rejected() {
        let mut wrong_seed = tv1_input();
        wrong_seed.witness.secret = Secret::Seed(vec![1; 16]);
        assert_eq!(prove_statement(&wrong_seed), Err(StatementError::AddressMismatch));

        let mut wrong_path = tv1_input();
        wrong_path.witness.path[4] += 1;
        assert_eq!(prove_statement(&wrong_path), Err(StatementError::AddressMismatch));

        let mut other_account = dev_input();
        other_account.public.account = hex!("70997970c51812dc3a010c7d01b50e0d17dc79c8");
        assert_eq!(prove_statement(&other_account), Err(StatementError::AddressMismatch));

        let mut wrong_passphrase = dev_input();
        wrong_passphrase.witness.secret =
            Secret::Mnemonic { sentence: DEV_MNEMONIC.to_vec(), passphrase: b"x".to_vec() };
        assert_eq!(prove_statement(&wrong_passphrase), Err(StatementError::AddressMismatch));

        let mut mismatched_kind = tv1_input();
        mismatched_kind.public.hash_id = HashId::Bip39Mnemonic;
        assert_eq!(prove_statement(&mismatched_kind), Err(StatementError::HashIdMismatch));

        let mut short_seed = tv1_input();
        short_seed.witness.secret = Secret::Seed(vec![0; 15]);
        assert_eq!(prove_statement(&short_seed), Err(StatementError::SeedLength(15)));

        let mut long_path = tv1_input();
        long_path.witness.path = vec![0; MAX_PATH_LEN + 1];
        assert_eq!(prove_statement(&long_path), Err(StatementError::PathTooLong(11)));
    }
}
