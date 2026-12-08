//! Public key registry precompile: stores a Falcon-512 public key once so that
//! an account's auth blobs can omit it.

mod abi;
pub use abi::IPqKeyRegistry;

mod precompile;
pub use precompile::PqKeyRegistryPrecompile;
