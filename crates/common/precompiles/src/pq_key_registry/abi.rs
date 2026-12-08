//! ABI definitions for the public key registry precompile.

use alloy_sol_types::sol;

sol! {
    /// Public key registry ABI (`docs/pq/SPEC.md`, section 3, "Registered
    /// public keys").
    interface IPqKeyRegistry {
        /// The key of `account` was registered under `authenticator`.
        event KeyRegistered(address indexed account, address indexed authenticator);

        /// ETH was attached to a call.
        error NonPayable();

        /// `register` was called in a static context.
        error StaticCall();

        /// The authenticator is not one the registry holds keys for (only Falcon-512).
        error UnsupportedScheme();

        /// The public key is not exactly the scheme's length.
        error InvalidPublicKey();

        /// Stores `publicKey` for `account = keccak256(authenticator || publicKey)[12..]` and
        /// returns `account`. Registering a key that is already registered changes nothing.
        function register(address authenticator, bytes calldata publicKey) external returns (address account);

        /// The key registered for `account`, or the zero address and empty bytes.
        function registeredKey(address account) external view returns (address authenticator, bytes memory publicKey);
    }
}
