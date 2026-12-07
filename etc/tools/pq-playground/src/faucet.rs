use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use alloy_primitives::{Address, B256, U256};
use axum::http::StatusCode;
use base_pq_playground_wasm::{Eip1559Request, PlaygroundKey, PlaygroundScheme};
use serde_json::json;
use tokio::sync::Mutex;

use crate::{ApiError, DevnetRpc};

/// Sends devnet ETH from a funding key, at most once per cooldown per address.
#[derive(Debug)]
pub struct Faucet {
    key: PlaygroundKey,
    amount: U256,
    cooldown: Duration,
    chain_id: u64,
    /// When each address was last funded. Held across a send so concurrent requests use distinct nonces.
    funded: Mutex<HashMap<Address, Instant>>,
}

impl Faucet {
    /// Gas limit of a faucet transfer: enough for a recipient whose `receive` does nothing.
    pub const GAS_LIMIT: u64 = 50_000;

    /// A faucet paying `amount` wei from the secp256k1 key `key` on `chain_id`.
    pub fn new(key: B256, amount: U256, cooldown: Duration, chain_id: u64) -> eyre::Result<Self> {
        let key = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, key.0)?;
        Ok(Self { key, amount, cooldown, chain_id, funded: Mutex::default() })
    }

    /// The funding account.
    pub fn address(&self) -> Address {
        self.key.address()
    }

    /// Wei sent per request.
    pub const fn amount(&self) -> U256 {
        self.amount
    }

    /// Sends [`Self::amount`] to `to` and returns the transaction hash without waiting for inclusion.
    ///
    /// # Errors
    /// 429 when `to` was funded within the cooldown, 502 when the devnet RPC fails.
    pub async fn fund(&self, rpc: &DevnetRpc, to: Address) -> Result<B256, ApiError> {
        let mut funded = self.funded.lock().await;
        if funded.get(&to).is_some_and(|last| last.elapsed() < self.cooldown) {
            return Err(ApiError {
                status: StatusCode::TOO_MANY_REQUESTS,
                message: format!("{to} was funded less than {}s ago", self.cooldown.as_secs()),
                code: None,
            });
        }
        let hash = self.send(rpc, to).await.map_err(|error| ApiError::rpc(&error))?;
        funded.insert(to, Instant::now());
        Ok(hash)
    }

    async fn send(&self, rpc: &DevnetRpc, to: Address) -> eyre::Result<B256> {
        let from = self.address();
        let nonce = rpc.quantity("eth_getTransactionCount", json!([from, "pending"])).await?;
        let gas_price = rpc.quantity("eth_gasPrice", json!([])).await?;
        let tip = rpc.quantity("eth_maxPriorityFeePerGas", json!([])).await?;
        let tx = Eip1559Request {
            chain_id: self.chain_id,
            nonce,
            max_fee_per_gas: gas_price.saturating_mul(2).saturating_add(tip),
            max_priority_fee_per_gas: tip,
            gas_limit: Self::GAS_LIMIT,
            to: Some(to),
            value: self.amount,
            data: Default::default(),
        }
        .sign(&self.key)?;
        let hash = rpc.call("eth_sendRawTransaction", json!([tx.raw])).await?;
        Ok(serde_json::from_value(hash)?)
    }
}
