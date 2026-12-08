use alloc::vec::Vec;

use alloy_primitives::{Address, Keccak256, address};

use crate::PqScheme;

/// The public key registry (`docs/pq/SPEC.md`, section 3, "Registered public keys"): a precompile
/// that stores a Falcon-512 public key once, so that the account's auth blobs can omit it.
///
/// The entry for an account is the **code** of [`Self::entry_address`], `0xFE || scheme_id ||
/// public_key`, with that address's nonce set to 1. Reading it is one account read and one code
/// read, where 897 bytes in storage would be 29 slot reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PqKeyRegistry;

impl PqKeyRegistry {
    /// Address of the registry precompile.
    pub const ADDRESS: Address = address!("0x813000000000000000000000000000000000aa05");

    /// Domain of [`Self::entry_address`].
    pub const ENTRY_DOMAIN: &'static [u8] = b"base:pq-key-registry:v1";

    /// First byte of an entry: the `INVALID` opcode, so calling an entry fails.
    pub const ENTRY_PREFIX: u8 = 0xFE;

    /// The only scheme the registry accepts. The other schemes' keys are 32 to 67 bytes, so a
    /// lookup would cost more than the bytes it saves.
    pub const SCHEME: PqScheme = PqScheme::Falcon512;

    /// Length of a Falcon-512 entry: prefix, scheme id and the 897-byte key.
    pub const ENTRY_LEN: usize = 2 + Self::SCHEME.public_key_len();

    /// Intrinsic gas a key-omitted auth blob pays on top of its `auth_cost`: one cold account
    /// access (2,600) plus copying the 899-byte entry at 3 gas per word, rounded up.
    pub const KEY_LOAD_COST: u64 = 2_700;

    /// Gas of a `register` that creates an entry, before the per-byte part: a new account.
    pub const KEY_REGISTER_BASE: u64 = 25_000;

    /// Gas per byte of a new entry, the code-deposit price.
    pub const KEY_REGISTER_BYTE: u64 = 200;

    /// `keccak256(ENTRY_DOMAIN || account)[12..]`, the address whose code is `account`'s entry.
    pub fn entry_address(account: Address) -> Address {
        let mut hasher = Keccak256::new();
        hasher.update(Self::ENTRY_DOMAIN);
        hasher.update(account);
        Address::from_word(hasher.finalize())
    }

    /// The entry code of `public_key` under `scheme`: `0xFE || scheme_id || public_key`.
    pub fn entry_code(scheme: PqScheme, public_key: &[u8]) -> Vec<u8> {
        [&[Self::ENTRY_PREFIX, scheme.id()][..], public_key].concat()
    }

    /// The scheme and public key an entry holds, or `None` for code that is not an entry: no
    /// prefix, an unknown scheme id, or a key of the wrong length for its scheme.
    pub fn decode_entry(code: &[u8]) -> Option<(PqScheme, &[u8])> {
        let [prefix, id, public_key @ ..] = code else {
            return None;
        };
        let scheme = PqScheme::from_id(*id)?;
        (*prefix == Self::ENTRY_PREFIX && public_key.len() == scheme.public_key_len())
            .then_some((scheme, public_key))
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::keccak256;

    use super::*;

    #[test]
    fn entry_address_follows_the_spec_formula() {
        let account = Address::repeat_byte(0x42);
        let expected =
            keccak256([b"base:pq-key-registry:v1".as_slice(), account.as_slice()].concat());
        assert_eq!(PqKeyRegistry::entry_address(account), Address::from_slice(&expected[12..]));
        assert_ne!(PqKeyRegistry::entry_address(account), account);
    }

    #[test]
    fn entries_round_trip_and_anything_else_is_not_an_entry() {
        let key = [0x0a; 897];
        let code = PqKeyRegistry::entry_code(PqScheme::Falcon512, &key);
        assert_eq!(code.len(), PqKeyRegistry::ENTRY_LEN);
        assert_eq!(code.len(), 899);
        assert_eq!(&code[..2], &[0xFE, 0x01]);
        assert_eq!(PqKeyRegistry::decode_entry(&code), Some((PqScheme::Falcon512, &key[..])));

        assert_eq!(PqKeyRegistry::decode_entry(&[]), None);
        assert_eq!(PqKeyRegistry::decode_entry(&code[..code.len() - 1]), None, "short key");
        let mut other_prefix = code.clone();
        other_prefix[0] = 0x00;
        assert_eq!(PqKeyRegistry::decode_entry(&other_prefix), None);
        let mut unknown_scheme = code;
        unknown_scheme[1] = 0x04;
        assert_eq!(PqKeyRegistry::decode_entry(&unknown_scheme), None);
    }

    #[test]
    fn gas_constants_match_the_spec() {
        assert_eq!(
            PqKeyRegistry::KEY_REGISTER_BASE
                + PqKeyRegistry::KEY_REGISTER_BYTE * PqKeyRegistry::ENTRY_LEN as u64,
            204_800
        );
        let copy = 3 * (PqKeyRegistry::ENTRY_LEN as u64).div_ceil(32);
        assert!(PqKeyRegistry::KEY_LOAD_COST >= 2_600 + copy);
        assert_eq!(PqKeyRegistry::KEY_LOAD_COST, 2_700);
    }
}
