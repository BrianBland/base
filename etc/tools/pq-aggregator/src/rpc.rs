use std::time::Duration;

use alloy_primitives::{B256, Bytes, keccak256};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// Canonical identity of a block.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BlockId {
    /// L2 block number.
    pub number: u64,
    /// L2 block hash.
    pub hash: B256,
}

/// Block metadata and the hashes needed to validate its raw transactions.
#[derive(Debug)]
pub struct BlockHeader {
    /// Block identity.
    pub id: BlockId,
    /// Block parent hash.
    pub parent_hash: B256,
    /// Unix block timestamp in milliseconds.
    pub timestamp_ms: u64,
    transactions: Vec<B256>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcBlock {
    number: String,
    timestamp: String,
    timestamp_ms: Option<String>,
    hash: B256,
    parent_hash: B256,
    transactions: Vec<B256>,
}

#[derive(Debug, Deserialize)]
pub struct Reply {
    jsonrpc: String,
    id: usize,
    result: Option<Value>,
    error: Option<Value>,
}

impl Reply {
    fn result<T: DeserializeOwned>(self) -> Result<T> {
        ensure!(self.jsonrpc == "2.0", "unexpected JSON-RPC version");
        if let Some(error) = self.error {
            bail!("JSON-RPC error: {error}");
        }
        serde_json::from_value(self.result.context("JSON-RPC result is missing or null")?)
            .context("invalid JSON-RPC result")
    }
}

/// Synchronous client for the L2 execution JSON-RPC API.
#[derive(Debug)]
pub struct Rpc {
    agent: ureq::Agent,
    url: String,
}

impl Rpc {
    /// Configure a client with a finite per-request timeout.
    pub fn new(url: String) -> Self {
        let config =
            ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build();
        Self { agent: ureq::Agent::new_with_config(config), url }
    }

    /// Parse a hexadecimal RPC quantity.
    pub fn quantity(quantity: &str) -> Result<u64> {
        let digits = quantity.strip_prefix("0x").context("missing 0x RPC quantity prefix")?;
        u64::from_str_radix(digits, 16).with_context(|| format!("invalid RPC quantity {quantity}"))
    }

    fn post<T: DeserializeOwned>(&self, request: Value) -> Result<T> {
        Ok(self
            .agent
            .post(&self.url)
            .send_json(request)?
            .body_mut()
            .with_config()
            .limit(32 * 1024 * 1024)
            .read_json()?)
    }

    /// Call a single JSON-RPC method.
    pub fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        (|| {
            let reply: Reply = self.post(request)?;
            ensure!(reply.id == 1, "unexpected JSON-RPC response id");
            reply.result()
        })()
        .with_context(|| method.to_owned())
    }

    /// Fetch the current head block number.
    pub fn head(&self) -> Result<u64> {
        Self::quantity(&self.call::<String>("eth_blockNumber", json!([]))?)
    }

    /// Fetch a canonical block by number without fetching any transaction bytes.
    pub fn header(&self, number: u64) -> Result<BlockHeader> {
        let block: RpcBlock = self
            .call("eth_getBlockByNumber", json!([format!("{number:#x}"), false]))
            .with_context(|| format!("L2 block {number}"))?;
        ensure!(
            Self::quantity(&block.number)? == number,
            "RPC returned the wrong block for {number}"
        );
        let timestamp_ms = if let Some(timestamp_ms) = &block.timestamp_ms {
            Self::quantity(timestamp_ms)?
        } else {
            Self::quantity(&block.timestamp)?
                .checked_mul(1000)
                .context("block timestamp overflow")?
        };
        Ok(BlockHeader {
            id: BlockId { number, hash: block.hash },
            parent_hash: block.parent_hash,
            timestamp_ms,
            transactions: block.transactions,
        })
    }

    /// Visit hash-checked raw transactions in canonical order, using bounded RPC batches.
    pub fn raw_transactions(
        &self,
        block: &BlockHeader,
        mut visit: impl FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        const RPC_BATCH: usize = 64;
        for (batch, hashes) in block.transactions.chunks(RPC_BATCH).enumerate() {
            let requests: Vec<_> = (0..hashes.len()).map(|id| {
                let index = batch * RPC_BATCH + id;
                json!({"jsonrpc": "2.0", "id": id, "method": "eth_getRawTransactionByBlockHashAndIndex",
                    "params": [block.id.hash, format!("{index:#x}")]})
            }).collect();
            let mut replies: Vec<Reply> = self.post(json!(requests)).with_context(|| {
                format!(
                    "eth_getRawTransactionByBlockHashAndIndex block {} batch {batch}",
                    block.id.number
                )
            })?;
            ensure!(
                replies.len() == hashes.len(),
                "incomplete raw transaction batch for block {}",
                block.id.number
            );
            replies.sort_unstable_by_key(|reply| reply.id);
            for (id, (reply, expected)) in replies.into_iter().zip(hashes).enumerate() {
                let index = batch * RPC_BATCH + id;
                ensure!(
                    reply.id == id,
                    "invalid RPC batch response id in block {}",
                    block.id.number
                );
                let raw: Bytes = reply.result().with_context(|| {
                    format!("raw transaction {index} in block {}", block.id.number)
                })?;
                ensure!(
                    keccak256(&raw) == *expected,
                    "raw transaction hash mismatch at block {} index {index}",
                    block.id.number
                );
                visit(&raw).with_context(|| {
                    format!("extracting transaction {expected} in block {}", block.id.number)
                })?;
            }
        }
        Ok(())
    }
}
