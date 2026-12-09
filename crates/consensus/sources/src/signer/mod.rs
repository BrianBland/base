//! Signer utilities for the base node.
//!
//! We currently support four types of block signers:
//!
//! 1. A local block signer that is used to sign blocks with a locally available private key.
//! 2. A local post-quantum block signer, see `docs/pq/SPEC.md` section 7.
//! 3. A local post-quantum epoch signer, see `docs/pq/SPEC.md` section 7.1.
//! 4. A remote block signer that is used to sign blocks with a remote private key.

use std::{fmt::Debug, sync::Arc};

use alloy_primitives::{Address, ChainId};
use alloy_signer::SignerSync;
use base_common_pq::{PqSigner, RotatingEpochSigner};
use base_common_rpc_types_engine::{BlockSignature, PayloadHash};
use derive_more::From;
use tracing::warn;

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
    /// A local post-quantum key certifying rotating epoch trees that sign each block. Its blocks
    /// gossip only once PQ block signing is active.
    LocalPqEpoch(#[from] Arc<RotatingEpochSigner>),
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
    /// A local post-quantum epoch signer.
    LocalPqEpoch(Arc<RotatingEpochSigner>),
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
            Self::LocalPqEpoch(signer) => Ok(BlockSignerHandler::LocalPqEpoch(signer)),
            Self::Remote(signer) => Ok(BlockSignerHandler::Remote(signer.start().await?)),
        }
    }
}

impl BlockSignerHandler {
    /// Signs a payload with the signer.
    ///
    /// Returns `None` without signing when the signature could not be gossiped: a post-quantum
    /// signature is publishable only once PQ block signing is active at the block's `timestamp`,
    /// and producing one is expensive. An epoch signer also returns `None` while its next epoch is
    /// not ready (the current one is exhausted or does not cover `timestamp`): skipping one block
    /// is recoverable, and the replacement epoch is already building. Before activation it keeps
    /// its epoch fresh, so the first block after activation is signed.
    pub async fn sign_block(
        &self,
        payload_hash: PayloadHash,
        chain_id: ChainId,
        sender_address: Address,
        timestamp: u64,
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
            Self::LocalPqEpoch(signer) if !pq_block_signing_active => {
                signer.refresh(timestamp);
                return Ok(None);
            }
            Self::LocalPqEpoch(signer) => match signer.sign_for_timestamp(&message, timestamp) {
                Ok(signature) => BlockSignature::Epoch(Box::new(signature)),
                Err(error) => {
                    warn!(target: "block_signer", %error, timestamp, "Skipping block until the next signing epoch is ready");
                    return Ok(None);
                }
            },
            Self::Remote(signer) => {
                signer.sign_block_v1(payload_hash, chain_id, sender_address).await?.into()
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use alloy_primitives::B256;
    use base_common_pq::{EpochCertificate, EpochXmss, PqScheme};

    use super::*;

    const CHAIN_ID: ChainId = 8453;

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
    }

    #[tokio::test]
    async fn local_pq_signer_signs_the_block_signature_message() {
        let signer = Arc::new(PqSigner::from_seed(PqScheme::Falcon512, [3; 32]));
        let payload_hash = PayloadHash(B256::repeat_byte(9));
        let handler = BlockSigner::from(Arc::clone(&signer)).start().await.unwrap();

        let signature = handler
            .sign_block(payload_hash, CHAIN_ID, signer.address(), now(), true)
            .await
            .unwrap();

        let Some(BlockSignature::Pq { scheme, public_key, signature }) = signature else {
            panic!("a PQ signer produces a PQ signature, got {signature:?}");
        };
        assert_eq!(scheme.address(&public_key), signer.address());
        assert!(scheme.verify(&public_key, &payload_hash.signature_message(CHAIN_ID), &signature));
    }

    #[tokio::test]
    async fn local_epoch_signer_signs_the_block_signature_message_only_once_active() {
        let root = Arc::new(PqSigner::from_seed(PqScheme::Falcon512, [3; 32]));
        let signer = Arc::new(RotatingEpochSigner::new(
            Arc::clone(&root),
            EpochCertificate::BLOCK_DOMAIN,
            CHAIN_ID,
        ));
        let payload_hash = PayloadHash(B256::repeat_byte(9));
        let handler = BlockSigner::from(signer).start().await.unwrap();

        let inactive =
            handler.sign_block(payload_hash, CHAIN_ID, root.address(), now(), false).await;
        assert_eq!(inactive.unwrap(), None);

        let signature =
            handler.sign_block(payload_hash, CHAIN_ID, root.address(), now(), true).await;
        let Some(BlockSignature::Epoch(epoch)) = signature.unwrap() else {
            panic!("an epoch signer produces an epoch signature");
        };
        let certificate = &epoch.certificate;
        assert_eq!(certificate.root_scheme.address(&certificate.root_public_key), root.address());
        assert!(epoch.verify(
            EpochCertificate::BLOCK_DOMAIN,
            CHAIN_ID,
            now(),
            &payload_hash.signature_message(CHAIN_ID)
        ));
    }

    #[tokio::test]
    async fn local_pq_signer_does_not_sign_before_pq_block_signing_is_active() {
        let signer = Arc::new(PqSigner::from_seed(PqScheme::Falcon512, [3; 32]));
        let handler = BlockSigner::from(Arc::clone(&signer)).start().await.unwrap();

        let signature = handler
            .sign_block(PayloadHash(B256::repeat_byte(9)), CHAIN_ID, signer.address(), now(), false)
            .await
            .unwrap();

        assert_eq!(signature, None);
    }

    /// Each way the current epoch becomes unusable skips blocks without failing, starts the next
    /// epoch, and the same handler then signs again: idle past expiry before activation, a block
    /// timestamp past expiry, and every leaf claimed.
    #[tokio::test]
    async fn local_epoch_signer_skips_blocks_until_its_next_epoch_then_signs_again() {
        let root = Arc::new(PqSigner::from_seed(PqScheme::Falcon512, [3; 32]));
        let signer = Arc::new(RotatingEpochSigner::new(
            Arc::clone(&root),
            EpochCertificate::BLOCK_DOMAIN,
            CHAIN_ID,
        ));
        let handler = BlockSigner::from(Arc::clone(&signer)).start().await.unwrap();
        let payload_hash = PayloadHash(B256::repeat_byte(9));
        let message = payload_hash.signature_message(CHAIN_ID);

        for unusable in ["idle past expiry", "expired at the block timestamp", "exhausted"] {
            let epoch = signer.current();
            let past_expiry = epoch.certificate().valid_until + 1;
            let (timestamp, active) = match unusable {
                "idle past expiry" => (past_expiry, false),
                "expired at the block timestamp" => (past_expiry, true),
                _ => {
                    while epoch.sign(&B256::ZERO).is_ok() {}
                    assert_eq!(epoch.leaves_claimed(), EpochXmss::LEAVES);
                    (now(), true)
                }
            };
            let skipped =
                handler.sign_block(payload_hash, CHAIN_ID, root.address(), timestamp, active).await;
            assert_eq!(skipped.unwrap(), None, "{unusable}");

            let deadline = Instant::now() + Duration::from_secs(120);
            while Arc::ptr_eq(&signer.current(), &epoch) {
                assert!(Instant::now() < deadline, "{unusable}: the next epoch never arrived");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let signed = handler.sign_block(payload_hash, CHAIN_ID, root.address(), now(), true);
            let Some(BlockSignature::Epoch(signature)) = signed.await.unwrap() else {
                panic!("{unusable}: the next epoch signs");
            };
            assert_ne!(signature.certificate.epoch_root, epoch.certificate().epoch_root);
            assert!(signature.verify(EpochCertificate::BLOCK_DOMAIN, CHAIN_ID, now(), &message));
        }
    }
}
