#![doc = include_str!("../README.md")]

mod error;
pub use error::PlaygroundError;

mod scheme;
pub use scheme::PlaygroundScheme;

mod key;
pub use key::PlaygroundKey;

mod call;
pub use call::PlaygroundCall;

mod base_tx;
pub use base_tx::{BaseTxRequest, BaseTxSigner, SignedBaseTx};

mod registry;
pub use registry::PlaygroundKeyRegistry;

mod configurable;
pub use configurable::ConfigurableAccount;

mod eip1559;
pub use eip1559::{Eip1559Request, SignedEip1559Tx};

mod recovery;
pub use recovery::{RecoveryTx, RecoveryTxBody, RecoveryTxRequest};

mod multisig;
pub use multisig::{MultisigExecution, MultisigSigners, PqMultisig};

mod playground;
pub use playground::{KeyInfo, Playground, PlaygroundRequest, SchemeInfo};

#[cfg(target_arch = "wasm32")]
mod wasm;
