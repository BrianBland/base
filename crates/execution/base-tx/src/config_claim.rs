//! The state a configurable account's authorization depends on.

use alloy_primitives::{Address, B256};

use crate::TxAuthError;

/// What state must hold for a configurable account's authorization to stand:
/// the configuration the owners signed under, which
/// [`TransactionAuthorizer`](crate::TransactionAuthorizer) has checked
/// without reading state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountConfigClaim {
    /// The configurable account.
    pub account: Address,
    /// `config_hash(config)` of the configuration carried by the transaction.
    pub config_hash: B256,
    /// The configuration's version.
    pub version: u64,
}

impl AccountConfigClaim {
    /// Checks the claim against `stored`, the account's stored configuration
    /// hash. A zero hash (the account has never transacted) accepts only a
    /// version-0 configuration, which already derives the account; otherwise
    /// the configuration must hash to `stored`.
    ///
    /// Returns `true` when this is the account's first use, so whoever includes
    /// the transaction records [`Self::config_hash`].
    ///
    /// # Errors
    /// Returns [`TxAuthError::StaleAccountConfig`] when the claim does not
    /// hold.
    pub fn check(&self, stored: B256) -> Result<bool, TxAuthError> {
        if stored.is_zero() && self.version == 0 {
            Ok(true)
        } else if !stored.is_zero() && stored == self.config_hash {
            Ok(false)
        } else {
            Err(TxAuthError::StaleAccountConfig)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_spec_state_rule() {
        let claim = |version| AccountConfigClaim {
            account: Address::repeat_byte(0x11),
            config_hash: B256::repeat_byte(0xcc),
            version,
        };
        assert_eq!(claim(0).check(B256::ZERO), Ok(true), "new account, version 0");
        assert_eq!(claim(1).check(B256::ZERO), Err(TxAuthError::StaleAccountConfig));
        assert_eq!(claim(0).check(B256::repeat_byte(0xcc)), Ok(false), "matching hash");
        assert_eq!(claim(3).check(B256::repeat_byte(0xcc)), Ok(false), "matching hash");
        assert_eq!(
            claim(0).check(B256::repeat_byte(0xdd)),
            Err(TxAuthError::StaleAccountConfig),
            "changed configuration"
        );
    }
}
