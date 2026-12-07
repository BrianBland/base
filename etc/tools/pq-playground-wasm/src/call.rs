use alloy_primitives::{Address, Bytes, U256};
use serde::Deserialize;

/// One call made by a transaction or by the 2-of-2 account.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlaygroundCall {
    /// Callee.
    pub to: Address,
    /// Wei sent with the call.
    #[serde(default)]
    pub value: U256,
    /// Calldata.
    #[serde(default)]
    pub data: Bytes,
}
