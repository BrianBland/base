//! The account state a Base transaction's authorization depends on.

use alloy_primitives::{Address, B256, KECCAK256_EMPTY};

use crate::TxAuthError;

/// What the stored configuration hash of an account must be for a
/// transaction's authorization of that account to stand. The signatures or
/// the proof behind it are checked by
/// [`TransactionAuthorizer`](crate::TransactionAuthorizer) without reading
/// state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountConfigClaim {
    /// The account.
    pub account: Address,
    /// `config_hash(config)` of the configuration the transaction carries, or
    /// zero for [`AccountClaimKind::Secp256k1Key`].
    pub config_hash: B256,
    /// How the account was authorized.
    pub kind: AccountClaimKind,
}

/// How an account was authorized, which decides the state rule of
/// [`AccountConfigClaim::check`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountClaimKind {
    /// Owner signatures under a configuration at `version`.
    Owners {
        /// The configuration's version.
        version: u64,
    },
    /// A seed-ownership recovery that hands the account to the configuration.
    Recovery,
    /// The account's own secp256k1 key, once `PqAccountRecovery` is active: a
    /// recovered account's secp256k1 key is retired.
    Secp256k1Key,
}

impl AccountConfigClaim {
    /// A claim that `account`'s own secp256k1 key still controls it.
    pub const fn secp256k1_key(account: Address) -> Self {
        Self { account, config_hash: B256::ZERO, kind: AccountClaimKind::Secp256k1Key }
    }

    /// Checks the claim against `stored`, the account's stored configuration
    /// hash:
    ///
    /// - owner signatures: with a hash stored, the configuration must hash to
    ///   it; without one, the configuration must be version 0 and derive the
    ///   account;
    /// - a recovery or a secp256k1 key: no hash may be stored.
    ///
    /// Returns `true` when whoever includes the transaction records
    /// [`Self::config_hash`]: the first use of a configurable account and a
    /// recovery.
    ///
    /// # Errors
    /// [`TxAuthError::ConfigAccountMismatch`] for a version-0 configuration
    /// that does not derive a new account, [`TxAuthError::StaleAccountConfig`]
    /// for any other configuration that does not match,
    /// [`TxAuthError::AccountAlreadyConfigured`] for a recovery of an account
    /// that has a configuration, and [`TxAuthError::RetiredSecp256k1Key`] for a
    /// secp256k1 signature by such an account.
    pub fn check(&self, stored: B256) -> Result<bool, TxAuthError> {
        match self.kind {
            AccountClaimKind::Owners { version: 0 } if stored.is_zero() => {
                if Address::from_slice(&self.config_hash[12..]) == self.account {
                    Ok(true)
                } else {
                    Err(TxAuthError::ConfigAccountMismatch)
                }
            }
            AccountClaimKind::Owners { .. } if !stored.is_zero() && stored == self.config_hash => {
                Ok(false)
            }
            AccountClaimKind::Owners { .. } => Err(TxAuthError::StaleAccountConfig),
            AccountClaimKind::Recovery if stored.is_zero() => Ok(true),
            AccountClaimKind::Recovery => Err(TxAuthError::AccountAlreadyConfigured),
            AccountClaimKind::Secp256k1Key if stored.is_zero() => Ok(false),
            AccountClaimKind::Secp256k1Key => Err(TxAuthError::RetiredSecp256k1Key),
        }
    }

    /// Checks `claims` in order, each paired with its account's stored hash,
    /// against that hash as the claims before it in the same transaction
    /// leave it: a claim that records its hash ([`Self::check`] returns
    /// `true`) is seen by a later claim on the same account, as when block
    /// execution applies them. A recovery naming its own account as secp256k1
    /// payer is therefore rejected.
    ///
    /// # Errors
    /// The first error of a claim's [`Self::check`].
    pub fn check_in_order<'a>(
        claims: impl IntoIterator<Item = (&'a Self, B256)>,
    ) -> Result<(), TxAuthError> {
        let mut recorded: Vec<(Address, B256)> = Vec::new();
        for (claim, stored) in claims {
            let current = recorded
                .iter()
                .find(|(account, _)| *account == claim.account)
                .map_or(stored, |(_, hash)| *hash);
            if claim.check(current)? {
                recorded.push((claim.account, claim.config_hash));
            }
        }
        Ok(())
    }

    /// Whether the claimed account must have no code ([`Self::check_code`]),
    /// so a caller reads the code hash only when it matters.
    pub fn requires_no_code(&self) -> bool {
        self.kind == AccountClaimKind::Recovery
    }

    /// Checks the claimed account's code, whose hash is `code_hash` (zero for
    /// an account that does not exist): a recovery requires the account to
    /// have none, so no contract or EIP-7702 delegate that trusts the old key
    /// survives it. Other claims accept any code.
    ///
    /// # Errors
    /// [`TxAuthError::RecoveryAccountHasCode`] for a recovery of an account
    /// with code.
    pub fn check_code(&self, code_hash: B256) -> Result<(), TxAuthError> {
        let has_code = !code_hash.is_zero() && code_hash != KECCAK256_EMPTY;
        if self.requires_no_code() && has_code {
            Err(TxAuthError::RecoveryAccountHasCode)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: B256 = B256::repeat_byte(0xcc);

    fn owners(account: Address, version: u64) -> AccountConfigClaim {
        AccountConfigClaim {
            account,
            config_hash: HASH,
            kind: AccountClaimKind::Owners { version },
        }
    }

    #[test]
    fn checks_the_spec_state_rule_for_owner_signatures() {
        let derived = Address::from_slice(&HASH[12..]);
        let other = Address::repeat_byte(0x11);
        assert_eq!(owners(derived, 0).check(B256::ZERO), Ok(true), "new account, version 0");
        assert_eq!(
            owners(other, 0).check(B256::ZERO),
            Err(TxAuthError::ConfigAccountMismatch),
            "version 0 that does not derive the account"
        );
        assert_eq!(owners(derived, 1).check(B256::ZERO), Err(TxAuthError::StaleAccountConfig));
        assert_eq!(owners(other, 0).check(HASH), Ok(false), "matching hash, recovered account");
        assert_eq!(owners(other, 3).check(HASH), Ok(false), "matching hash");
        assert_eq!(
            owners(derived, 0).check(B256::repeat_byte(0xdd)),
            Err(TxAuthError::StaleAccountConfig),
            "changed configuration"
        );
    }

    #[test]
    fn a_recovery_is_valid_only_once() {
        let claim = AccountConfigClaim {
            account: Address::repeat_byte(0x11),
            config_hash: HASH,
            kind: AccountClaimKind::Recovery,
        };
        assert_eq!(claim.check(B256::ZERO), Ok(true));
        assert_eq!(claim.check(HASH), Err(TxAuthError::AccountAlreadyConfigured), "replay");
    }

    /// Claims see the hashes earlier claims of the same transaction record:
    /// a recovery followed by a secp256k1 claim on the same account is
    /// rejected, though each alone holds against the empty stored hash.
    #[test]
    fn claims_are_checked_in_order_against_what_earlier_claims_record() {
        let account = Address::repeat_byte(0x11);
        let recovery =
            AccountConfigClaim { account, config_hash: HASH, kind: AccountClaimKind::Recovery };
        let k1 = AccountConfigClaim::secp256k1_key(account);
        let other_k1 = AccountConfigClaim::secp256k1_key(Address::repeat_byte(0x22));
        let empty = |claims: &[&AccountConfigClaim]| {
            AccountConfigClaim::check_in_order(claims.iter().map(|claim| (*claim, B256::ZERO)))
        };
        assert_eq!(empty(&[&recovery]), Ok(()));
        assert_eq!(empty(&[&k1]), Ok(()));
        assert_eq!(empty(&[&recovery, &k1]), Err(TxAuthError::RetiredSecp256k1Key));
        assert_eq!(empty(&[&recovery, &other_k1]), Ok(()));
        let derived = owners(Address::from_slice(&HASH[12..]), 0);
        assert_eq!(
            empty(&[&derived, &derived]),
            Ok(()),
            "a first use, then the same configuration"
        );
    }

    #[test]
    fn a_recovered_account_must_have_no_code() {
        let recovery = AccountConfigClaim {
            account: Address::repeat_byte(0x11),
            config_hash: HASH,
            kind: AccountClaimKind::Recovery,
        };
        assert_eq!(recovery.check_code(B256::ZERO), Ok(()), "no account");
        assert_eq!(recovery.check_code(KECCAK256_EMPTY), Ok(()), "no code");
        assert_eq!(
            recovery.check_code(B256::repeat_byte(0xab)),
            Err(TxAuthError::RecoveryAccountHasCode),
            "code or a delegation"
        );
        let k1 = AccountConfigClaim::secp256k1_key(Address::repeat_byte(0x11));
        assert_eq!(k1.check_code(B256::repeat_byte(0xab)), Ok(()));
    }

    #[test]
    fn a_secp256k1_key_is_retired_by_a_stored_configuration() {
        let claim = AccountConfigClaim::secp256k1_key(Address::repeat_byte(0x11));
        assert_eq!(claim.check(B256::ZERO), Ok(false));
        assert_eq!(claim.check(HASH), Err(TxAuthError::RetiredSecp256k1Key));
    }
}
