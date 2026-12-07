use std::{
    path::PathBuf,
    process::Stdio,
    time::{Duration, Instant},
};

use alloy_primitives::{B256, Bytes};
use axum::http::StatusCode;
use base_pq_playground_wasm::PlaygroundKey;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{io::AsyncWriteExt, process::Command};

use crate::ApiError;

/// The body of `POST /api/recovery/prove`: the private mnemonic and the public values of the recovery.
#[derive(Clone, Deserialize)]
pub struct RecoveryRequest {
    /// BIP-39 mnemonic of the account being recovered. Never logged.
    pub mnemonic: String,
    /// Address index under `m/44'/60'/0'/0`.
    pub index: u32,
    /// Chain id the recovery is for.
    pub chain_id: u64,
    /// The secp256k1 account being recovered.
    pub account: String,
    /// The commitment to the configurable-account configuration that becomes its owner and to the
    /// recovery transaction body (spec section 8.2), 32-byte hex.
    pub new_owner: String,
}

impl std::fmt::Debug for RecoveryRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecoveryRequest")
            .field("index", &self.index)
            .field("chain_id", &self.chain_id)
            .field("account", &self.account)
            .field("new_owner", &self.new_owner)
            .finish_non_exhaustive()
    }
}

/// A finished recovery proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryProof {
    /// The proof bytes printed by the prover.
    pub proof: Bytes,
    /// Length of [`Self::proof`].
    pub proof_len: usize,
    /// Prover wall time, in milliseconds.
    pub elapsed_ms: u128,
}

/// Runs the configured seed-ownership recovery prover, a separate local command.
#[derive(Debug, Clone)]
pub struct RecoveryProver {
    /// The prover command, if configured.
    pub command: Option<PathBuf>,
    /// Time after which the prover is killed.
    pub timeout: Duration,
}

impl RecoveryProver {
    /// Validates `request` and proves it with the configured command (see the crate README for the
    /// command's input and output).
    ///
    /// # Errors
    /// 400 for an invalid address or configuration hash or a mnemonic that does not derive `account`,
    /// 501 without a prover,
    /// 502 when the prover fails, times out or prints no proof.
    pub async fn prove(&self, request: RecoveryRequest) -> Result<RecoveryProof, ApiError> {
        let account = ApiError::parse_address("account", &request.account)?;
        let new_owner: B256 = request
            .new_owner
            .parse()
            .map_err(|_| ApiError::bad_request("new_owner must be a 32-byte commitment"))?;
        let derived = PlaygroundKey::from_mnemonic(&request.mnemonic, request.index)
            .map_err(|error| ApiError::bad_request(error.to_string()))?
            .address();
        if derived != account {
            return Err(ApiError::bad_request(format!(
                "the mnemonic derives {derived} at index {}, not {account}",
                request.index
            )));
        }
        let Some(command) = &self.command else {
            return Err(ApiError {
                status: StatusCode::NOT_IMPLEMENTED,
                message: "prover not configured".to_owned(),
                code: Some("prover_not_configured"),
            });
        };

        let input = json!({
            "mnemonic": request.mnemonic,
            "derivation_path": format!("m/44'/60'/0'/0/{}", request.index),
            "public_values": { "chain_id": request.chain_id, "account": account, "new_owner": new_owner },
        });
        let started = Instant::now();
        let output = tokio::time::timeout(self.timeout, Self::run(command, input.to_string()))
            .await
            .map_err(|_| Self::failed("timed out"))?
            .map_err(|error| Self::failed(&error.to_string()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let tail = stderr.lines().rev().take(5).collect::<Vec<_>>();
            return Err(Self::failed(&format!("{}: {}", output.status, tail.join(" | "))));
        }
        let proof: Bytes = serde_json::from_slice::<Value>(&output.stdout)
            .and_then(|mut printed| serde_json::from_value(printed["proof"].take()))
            .map_err(|error| Self::failed(&format!("no proof in its output: {error}")))?;
        Ok(RecoveryProof {
            proof_len: proof.len(),
            proof,
            elapsed_ms: started.elapsed().as_millis(),
        })
    }

    /// Runs `command` with `input` on standard input; it is killed if this future is dropped.
    async fn run(command: &PathBuf, input: String) -> std::io::Result<std::process::Output> {
        let mut child = Command::new(command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        stdin.write_all(input.as_bytes()).await?;
        drop(stdin);
        child.wait_with_output().await
    }

    fn failed(reason: &str) -> ApiError {
        ApiError {
            status: StatusCode::BAD_GATEWAY,
            message: format!("prover failed: {reason}"),
            code: Some("prover_failed"),
        }
    }
}
