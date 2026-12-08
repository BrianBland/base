use std::{fmt::Write as _, path::Path};

use alloy_primitives::{B256, Bytes};
use base_pq_playground_wasm::{SignedBaseTx, SignedEip1559Tx};
use eyre::{Result, WrapErr, ensure};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{Receipt, Rpc};

/// Transaction hash, inclusion and size measurements.
#[derive(Debug, Default, Serialize)]
pub struct TransactionRecord {
    /// Local transaction hash (also available when rejected).
    pub hash: B256,
    /// Included block height.
    pub block_number: Option<u64>,
    /// Included block hash, for comparing to the follower.
    pub block_hash: Option<B256>,
    /// Gas charged by the network.
    pub gas_used: Option<u64>,
    /// Size of the encoded EIP-2718 envelope in bytes.
    pub raw_bytes: usize,
    /// Size of the Base sender auth blob in bytes.
    pub sender_auth_bytes: Option<usize>,
    /// Size of the Base payer auth blob in bytes.
    pub payer_auth_bytes: Option<usize>,
}

/// One observable operation and its recorded outcome.
#[derive(Debug, Serialize)]
pub struct Step {
    /// Step label.
    pub step: String,
    /// `passed` (including expected rejection) or `failed`.
    pub status: &'static str,
    /// Signed transaction measurements, where applicable.
    pub transaction: Option<TransactionRecord>,
    /// Assertion results or error text.
    pub details: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    raw: Option<Bytes>,
}

impl Step {
    /// Creates an unfinished operation.
    pub fn new(step: impl Into<String>) -> Self {
        Self {
            step: step.into(),
            status: "pending",
            transaction: None,
            details: Value::Null,
            raw: None,
        }
    }

    /// Records and sends a Base transaction, requiring inclusion with successful calls.
    pub async fn submit_base(&mut self, rpc: &Rpc, signed: SignedBaseTx) -> Result<Receipt> {
        self.record_base(signed);
        self.submit(rpc).await
    }

    /// Records and sends an EIP-1559 transaction, requiring successful inclusion.
    pub async fn submit_eip1559(&mut self, rpc: &Rpc, signed: SignedEip1559Tx) -> Result<Receipt> {
        self.raw = Some(signed.raw);
        self.transaction = Some(TransactionRecord {
            hash: signed.hash,
            raw_bytes: signed.raw_len,
            ..Default::default()
        });
        self.submit(rpc).await
    }

    /// Records and submits a Base transaction that must be rejected for the given reason.
    pub async fn reject_base(
        &mut self,
        rpc: &Rpc,
        signed: SignedBaseTx,
        reason: &str,
    ) -> Result<Value> {
        self.record_base(signed);
        let error = rpc.expect_error("eth_sendRawTransaction", json!([self.raw]), reason).await?;
        Ok(json!({"rpc_error": error}))
    }

    /// Records and submits an EIP-1559 transaction that must be rejected for the given reason.
    pub async fn reject_eip1559(
        &mut self,
        rpc: &Rpc,
        signed: SignedEip1559Tx,
        reason: &str,
    ) -> Result<Value> {
        self.raw = Some(signed.raw);
        self.transaction = Some(TransactionRecord {
            hash: signed.hash,
            raw_bytes: signed.raw_len,
            ..Default::default()
        });
        let error = rpc.expect_error("eth_sendRawTransaction", json!([self.raw]), reason).await?;
        Ok(json!({"rpc_error": error}))
    }

    fn record_base(&mut self, signed: SignedBaseTx) {
        self.raw = Some(signed.raw);
        self.transaction = Some(TransactionRecord {
            hash: signed.hash,
            raw_bytes: signed.raw_len,
            sender_auth_bytes: Some(signed.sender_auth_len),
            payer_auth_bytes: Some(signed.payer_auth_len),
            ..Default::default()
        });
    }

    async fn submit(&mut self, rpc: &Rpc) -> Result<Receipt> {
        let tx = self.transaction.as_mut().expect("record before sending");
        let hash: B256 = rpc.request("eth_sendRawTransaction", json!([self.raw])).await?;
        ensure!(hash == tx.hash, "eth_sendRawTransaction returned {hash}, expected {}", tx.hash);
        let receipt = rpc.receipt(hash).await?;
        tx.block_number = Some(receipt.block_number.to());
        tx.block_hash = Some(receipt.block_hash);
        tx.gas_used = Some(receipt.gas_used.to());
        ensure!(
            receipt.transaction_hash == hash,
            "eth_getTransactionReceipt returned a receipt for {} instead of {hash}",
            receipt.transaction_hash
        );
        ensure!(receipt.status.to::<u64>() == 1, "eth_getTransactionReceipt: {hash} reverted");
        Ok(receipt)
    }

    /// Finalizes the operation, retaining raw signed bytes for failures.
    pub fn finish(&mut self, result: Result<Value>) {
        match result {
            Ok(details) => {
                self.status = "passed";
                self.details = details;
                self.raw = None;
            }
            Err(error) => {
                self.status = "failed";
                self.details = json!({"error": format!("{error:#}")});
            }
        }
    }
}

/// Structured results and chain summary for one e2e run.
#[derive(Debug, Default)]
pub struct Report {
    /// Check results, in their execution order.
    pub steps: Vec<Step>,
    /// Read-only chain observations.
    pub chain: Option<Value>,
}

impl Report {
    /// Adds one check and emits its JSON line immediately.
    pub fn push(&mut self, mut step: Step, result: Result<Value>) {
        step.finish(result);
        println!("{}", json!(step));
        self.steps.push(step);
    }

    /// Whether any required operation failed.
    pub fn failed(&self) -> bool {
        self.steps.iter().any(|step| step.status == "failed")
    }

    /// Returns a Markdown table and chain summary with the same data as the JSON lines.
    pub fn markdown(&self) -> String {
        let mut text = String::from(
            "# Base PQ devnet report\n\n| Step | Status | Hash | Block | Block hash | Gas used | Raw bytes | Sender auth bytes | Payer auth bytes | Details |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n",
        );
        let opt = |value: Option<u64>| value.map_or_else(|| "—".into(), |value| value.to_string());
        for step in &self.steps {
            let tx = step.transaction.as_ref();
            let mut details = step.details.to_string();
            if let Some(raw) = &step.raw {
                let _ = write!(details, "; raw transaction: {raw}");
            }
            let _ = writeln!(
                text,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                step.step,
                step.status,
                tx.map_or_else(|| "—".into(), |tx| tx.hash.to_string()),
                opt(tx.and_then(|tx| tx.block_number)),
                tx.and_then(|tx| tx.block_hash).map_or_else(|| "—".into(), |hash| hash.to_string()),
                opt(tx.and_then(|tx| tx.gas_used)),
                opt(tx.map(|tx| tx.raw_bytes as u64)),
                opt(tx.and_then(|tx| tx.sender_auth_bytes).map(|len| len as u64)),
                opt(tx.and_then(|tx| tx.payer_auth_bytes).map(|len| len as u64)),
                details.replace('|', "\\|").replace('\n', " "),
            );
        }
        if let Some(chain) = &self.chain {
            let _ = writeln!(text, "\n## Chain summary\n\n```json\n{chain:#}\n```");
        }
        text
    }

    /// Writes the report if requested, and returns an error if any required step failed.
    pub fn complete(&self, out: Option<&Path>) -> Result<()> {
        if let Some(chain) = &self.chain {
            println!("{}", json!({"chain_summary": chain}));
        }
        if let Some(out) = out {
            std::fs::write(out, self.markdown()).wrap_err("cannot write Markdown report")?;
        }
        ensure!(!self.failed(), "one or more checks failed; see the report");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::B256;
    use serde_json::json;

    use super::*;

    #[test]
    fn markdown_has_one_row_per_step_and_preserves_rejection_and_sizes() {
        let mut report = Report::default();
        let mut step = Step::new("reject signature");
        step.transaction = Some(TransactionRecord {
            hash: B256::ZERO,
            raw_bytes: 200,
            sender_auth_bytes: Some(65),
            payer_auth_bytes: Some(0),
            ..Default::default()
        });
        report.push(step, Ok(json!({"rpc_error": "bad | signature\nnext"})));
        report.chain = Some(json!({"chain_id": 123}));
        let md = report.markdown();
        assert_eq!(md.lines().filter(|line| line.starts_with('|')).count(), 3);
        assert!(md.contains("| 200 | 65 | 0 |"));
        assert!(md.contains("bad \\| signature"));
        assert!(md.contains("\"chain_id\": 123"));
        assert!(!report.failed());
    }
}
