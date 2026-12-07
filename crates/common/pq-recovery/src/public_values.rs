//! The values a recovery proof commits to.

use alloy_primitives::{Address, B256};

/// The values a recovery proof commits to, in the order and encoding of
/// [`Self::to_bytes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryPublicValues {
    /// The secp256k1 account being recovered.
    pub account: Address,
    /// `config_hash` of the configuration that takes the account over.
    pub new_owner: B256,
    /// The chain the recovery is valid on.
    pub chain_id: u64,
    /// The derivation that was proven: 1 from a BIP-32 seed, 2 from a BIP-39
    /// mnemonic.
    pub hash_id: u8,
}

impl RecoveryPublicValues {
    /// Length of the encoding.
    pub const LEN: usize = 61;

    /// `account(20) || new_owner(32) || be64(chain_id) || hash_id(1)`.
    pub fn to_bytes(&self) -> [u8; Self::LEN] {
        let mut out = [0u8; Self::LEN];
        out[..20].copy_from_slice(self.account.as_slice());
        out[20..52].copy_from_slice(self.new_owner.as_slice());
        out[52..60].copy_from_slice(&self.chain_id.to_be_bytes());
        out[60] = self.hash_id;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_the_spec_layout() {
        let values = RecoveryPublicValues {
            account: Address::repeat_byte(0x11),
            new_owner: B256::repeat_byte(0x22),
            chain_id: 0x0102_0304_0506_0708,
            hash_id: 2,
        };
        let bytes = values.to_bytes();
        assert_eq!(&bytes[..20], &[0x11; 20]);
        assert_eq!(&bytes[20..52], &[0x22; 32]);
        assert_eq!(&bytes[52..60], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(bytes[60], 2);
    }
}
