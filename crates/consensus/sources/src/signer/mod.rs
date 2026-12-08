//! Signer utilities for the base node.
//!
//! We currently support three types of block signers:
//!
//! 1. A local block signer that is used to sign blocks with a locally available private key.
//! 2. A local post-quantum block signer, see `docs/pq/SPEC.md` section 7.
//! 3. A remote block signer that is used to sign blocks with a remote private key.

use std::{fmt::Debug, sync::Arc};

use alloy_primitives::{Address, ChainId};
use alloy_signer::SignerSync;
use base_common_pq::PqSigner;
use base_common_rpc_types_engine::{BlockSignature, PayloadHash};
use derive_more::From;

mod remote;
pub use remote::{
    CertificateError, ClientCert, RemoteSigner, RemoteSignerError, RemoteSignerHandler,
    RemoteSignerStartError,
};

/// A builder for a block signer.
#[derive(Debug, Clone, From)]
pub enum BlockSigner {
    /// A local block signer that is used to sign blocks with a locally available private key.
    Local(#[from] alloy_signer_local::PrivateKeySigner),
    /// A local post-quantum block signer. Its blocks gossip only once PQ block signing is active.
    LocalPq(#[from] Arc<PqSigner>),
    /// A remote block signer that is used to sign blocks with a remote private key.
    Remote(#[from] RemoteSigner),
}

/// A handler for a block signer.
#[derive(Debug)]
pub enum BlockSignerHandler {
    /// A local block signer that is used to sign blocks with a locally available private key.
    Local(alloy_signer_local::PrivateKeySigner),
    /// A local post-quantum block signer.
    LocalPq(Arc<PqSigner>),
    /// A remote block signer that is used to sign blocks with a remote private key.
    Remote(RemoteSignerHandler),
}

/// Errors that can occur when starting a block signer.
#[derive(Debug, thiserror::Error)]
pub enum BlockSignerStartError {
    /// Returned when starting the remote signer fails.
    #[error(transparent)]
    Remote(#[from] RemoteSignerStartError),
}

/// Errors that can occur when signing a block.
#[derive(Debug, thiserror::Error)]
pub enum BlockSignerError {
    /// An error that can occur when signing a block with a local signer.
    #[error(transparent)]
    Local(#[from] alloy_signer::Error),
    /// An error that can occur when signing a block with a remote signer.
    #[error(transparent)]
    Remote(#[from] RemoteSignerError),
}

impl BlockSigner {
    /// Starts a block signer.
    pub async fn start(self) -> Result<BlockSignerHandler, BlockSignerStartError> {
        match self {
            Self::Local(signer) => Ok(BlockSignerHandler::Local(signer)),
            Self::LocalPq(signer) => Ok(BlockSignerHandler::LocalPq(signer)),
            Self::Remote(signer) => Ok(BlockSignerHandler::Remote(signer.start().await?)),
        }
    }
}

impl BlockSignerHandler {
    /// Signs a payload with the signer.
    ///
    /// Returns `None` without signing when the signature could not be gossiped: a post-quantum
    /// signature is publishable only once PQ block signing is active at the block's timestamp,
    /// and producing one is expensive.
    pub async fn sign_block(
        &self,
        payload_hash: PayloadHash,
        chain_id: ChainId,
        sender_address: Address,
        pq_block_signing_active: bool,
    ) -> Result<Option<BlockSignature>, BlockSignerError> {
        let message = payload_hash.signature_message(chain_id);
        Ok(Some(match self {
            Self::Local(signer) => signer.sign_hash_sync(&message)?.into(),
            Self::LocalPq(signer)
                if !pq_block_signing_active || !signer.scheme().signs_blocks() =>
            {
                return Ok(None);
            }
            Self::LocalPq(signer) => BlockSignature::Pq {
                scheme: signer.scheme(),
                public_key: signer.public_key().to_vec().into(),
                signature: signer.sign(&message).into(),
            },
            Self::Remote(signer) => {
                signer.sign_block_v1(payload_hash, chain_id, sender_address).await?.into()
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::B256;
    use base_common_pq::PqScheme;

    use super::*;

    #[tokio::test]
    async fn local_pq_signer_signs_the_block_signature_message() {
        const CHAIN_ID: ChainId = 8453;
        let signer = Arc::new(PqSigner::from_seed(PqScheme::Falcon512, [3; 32]));
        let payload_hash = PayloadHash(B256::repeat_byte(9));
        let handler = BlockSigner::from(Arc::clone(&signer)).start().await.unwrap();

        let signature =
            handler.sign_block(payload_hash, CHAIN_ID, signer.address(), true).await.unwrap();

        let Some(BlockSignature::Pq { scheme, public_key, signature }) = signature else {
            panic!("a PQ signer produces a PQ signature, got {signature:?}");
        };
        assert_eq!(scheme.address(&public_key), signer.address());
        assert!(scheme.verify(&public_key, &payload_hash.signature_message(CHAIN_ID), &signature));
    }

    #[tokio::test]
    async fn local_pq_signer_does_not_sign_before_pq_block_signing_is_active() {
        let signer = Arc::new(PqSigner::from_seed(PqScheme::Falcon512, [3; 32]));
        let handler = BlockSigner::from(Arc::clone(&signer)).start().await.unwrap();

        let signature = handler
            .sign_block(PayloadHash(B256::repeat_byte(9)), 8453, signer.address(), false)
            .await
            .unwrap();

        assert_eq!(signature, None);
    }
}
