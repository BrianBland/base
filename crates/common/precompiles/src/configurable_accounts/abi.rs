//! ABI definitions for the configurable-account precompile.

use alloy_sol_types::sol;

sol! {
    /// Configurable-account precompile ABI (`docs/pq/SPEC.md`, section 4).
    ///
    /// A configurable account is controlled by a weighted set of owner keys.
    /// Only the hash of its configuration is stored here; each transaction
    /// carries the configuration and the owner signatures.
    interface IConfigurableAccounts {
        /// One owner and its weight towards the threshold.
        struct Owner { address owner; uint8 weight; }

        /// `account` changed its configuration to `version`.
        event ConfigUpdated(address indexed account, bytes32 salt, uint64 version, uint8 threshold, Owner[] owners);

        /// Precompile cannot be executed via delegatecall or callcode.
        error DelegateCallNotAllowed();

        /// ETH was attached to a call.
        error NonPayable();

        /// The caller has no stored configuration, so it is not a configurable account.
        error NotConfigurableAccount();

        /// `currentConfig` does not hash to the caller's stored configuration hash.
        error ConfigMismatch();

        /// A configuration, owner set or threshold is malformed.
        error InvalidConfig();

        /// Returns the stored configuration hash of `account`, zero before its first transaction.
        function getConfigHash(address account) external view returns (bytes32);

        /// Returns the account controlled by the version-0 configuration `[salt, 0, threshold, owners]`.
        function deriveAccount(bytes32 salt, uint8 threshold, Owner[] calldata owners) external pure returns (address);

        /// Replaces the caller's configuration with `[salt, version + 1, threshold, owners]`, where
        /// `currentConfig` is the RLP encoding of the caller's current configuration.
        function updateConfig(bytes calldata currentConfig, uint8 threshold, Owner[] calldata owners) external;
    }
}
