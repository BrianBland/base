//! Configurable-account precompile: stores each configurable account's
//! configuration hash and lets the account change its owners.

mod abi;
pub use abi::IConfigurableAccounts;

mod storage;
pub use storage::ConfigurableAccountsStorage;

mod dispatch;

mod precompile;
pub use precompile::ConfigurableAccounts;
