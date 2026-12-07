use std::{
    fs,
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use aggregation::{AggregateClaims, AggregateProof, OutputClaims, aggregate};
use alloy_eips::Decodable2718;
use alloy_primitives::{Address, B256};
use anyhow::{Context, Result, bail, ensure};
use base_common_consensus::{
    TxBaseConfigAuth, TxBaseConstants, TxBaseOwnerSignature, TxBasePqAuth, TxBaseSigned,
};
use base_common_pq::PqScheme;
use experimental_dispatch::ExperimentalProver;
use isa::Prover as _;
use lean_sphincs::{LeanSphincsPublicKey, LeanSphincsSignature, SIG_SIZE};
use serde::{Deserialize, Serialize};

use crate::{BlockHeader, BlockId, Rpc};

/// A leanSPHINCS public key, signed digest and signature.
pub type Witness = (LeanSphincsPublicKey, [u8; 32], LeanSphincsSignature);

/// Extracted witnesses and byte counts for consecutive L2 blocks.
#[derive(Debug, Default)]
pub struct Window {
    /// Canonical blocks in order.
    pub blocks: Vec<BlockId>,
    /// Last block's Unix timestamp in milliseconds.
    pub timestamp_ms: u64,
    /// All transactions, including those left unmodified.
    pub transactions: usize,
    /// Number of transactions with at least one aggregated signature.
    pub affected_transactions: usize,
    /// Raw transaction bytes for all transactions.
    pub raw_bytes: usize,
    /// Raw transaction bytes for affected transactions only.
    pub affected_bytes: usize,
    /// Witnesses in transaction, role and owner order.
    pub witnesses: Vec<Witness>,
}

impl Window {
    /// Extract witnesses from a raw transaction and account for its encoded bytes.
    pub fn extract(&mut self, raw: &[u8]) -> Result<()> {
        let mut payload = raw;
        let mut witnesses = Vec::new();
        if raw.first() == Some(&TxBaseConstants::BASE_TX_TYPE) {
            let signed = TxBaseSigned::decode_2718(&mut payload)
                .context("invalid Base transaction encoding")?;
            ensure!(payload.is_empty(), "trailing bytes after Base transaction");
            let tx = signed.tx();
            Self::extract_auth(
                signed.sender_auth(),
                tx.sender,
                || Ok(tx.sender_signature_hash()),
                &mut witnesses,
            )?;
            let payer = tx.payer.filter(|payer| *payer != TxBaseConstants::OPEN_PAYER);
            Self::extract_auth(
                signed.payer_auth(),
                payer,
                || {
                    let sender = signed
                        .recover_sender()
                        .context("recovering sender for payer signature hash")?;
                    Ok(tx.payer_signature_hash(sender))
                },
                &mut witnesses,
            )?;
        }
        self.transactions += 1;
        self.raw_bytes += raw.len();
        if !witnesses.is_empty() {
            self.affected_transactions += 1;
            self.affected_bytes += raw.len();
            self.witnesses.extend(witnesses);
        }
        Ok(())
    }

    fn extract_auth(
        auth: &[u8],
        account: Option<Address>,
        digest: impl FnOnce() -> Result<B256>,
        out: &mut Vec<Witness>,
    ) -> Result<()> {
        // An unnamed role uses raw secp256k1, not an authenticator prefix.
        let Some(account) = account else {
            return Ok(());
        };
        if TxBaseConfigAuth::is_selected_by(auth) {
            let auth =
                TxBaseConfigAuth::parse(auth).context("malformed configurable-account auth")?;
            if auth.signatures.iter().any(|sig| sig.scheme() == Some(PqScheme::LeanSphincs)) {
                let digest = auth.config.owner_digest(digest()?, account);
                for signature in auth.signatures {
                    if let TxBaseOwnerSignature::Pq(pq) = signature
                        && pq.scheme == PqScheme::LeanSphincs
                    {
                        out.push(Self::witness(pq, digest)?);
                    }
                }
            }
        } else if TxBasePqAuth::scheme_of(auth) == Some(PqScheme::LeanSphincs) {
            let pq = TxBasePqAuth::parse(auth).context("malformed leanSPHINCS auth")?;
            out.push(Self::witness(pq, digest()?)?);
        }
        Ok(())
    }

    fn witness(auth: TxBasePqAuth<'_>, digest: B256) -> Result<Witness> {
        Ok((
            LeanSphincsPublicKey::from_bytes(auth.public_key.try_into()?),
            digest.0,
            LeanSphincsSignature::from_bytes(auth.signature.try_into()?),
        ))
    }

    /// Fetch and extract one block's transactions.
    pub fn push(&mut self, rpc: &Rpc, header: &BlockHeader) -> Result<()> {
        rpc.raw_transactions(header, |raw| self.extract(raw))?;
        self.blocks.push(header.id);
        self.timestamp_ms = header.timestamp_ms;
        Ok(())
    }

    /// Human-readable inclusive block range.
    pub fn range(&self) -> String {
        match (self.blocks.first(), self.blocks.last()) {
            (Some(first), Some(last)) => format!("{}-{}", first.number, last.number),
            _ => "empty".into(),
        }
    }

    /// Bytes of leanSPHINCS signatures replaced by proofs.
    pub fn signature_bytes(&self) -> usize {
        self.witnesses.len() * SIG_SIZE
    }

    fn claims(witnesses: &[Witness]) -> AggregateClaims {
        let mut lean_sphincs: Vec<_> =
            witnesses.iter().map(|(key, digest, _)| (*key, *digest)).collect();
        lean_sphincs.sort_unstable();
        lean_sphincs.dedup();
        AggregateClaims { lean_sphincs, ..Default::default() }
    }
}

/// Sequential leanVM prover with a bounded number of signatures per leaf.
#[derive(Debug)]
pub struct Prover {
    threads: usize,
    leaf_size: usize,
}

impl Prover {
    const BASE_MIB: usize = 512;
    const PER_SIGNATURE_MIB: usize = 11;

    /// Configure proving and validate that the estimated memory budget fits at least one signature.
    pub fn new(threads: usize, max_signatures: usize, memory_budget_mib: usize) -> Result<Self> {
        ensure!(
            threads > 0 && max_signatures > 0,
            "threads and max-signatures-per-proof must be positive"
        );
        let leaf_size = max_signatures
            .min(memory_budget_mib.saturating_sub(Self::BASE_MIB) / Self::PER_SIGNATURE_MIB);
        ensure!(
            leaf_size > 0,
            "memory-budget-mib must be at least {} to prove one signature",
            Self::BASE_MIB + Self::PER_SIGNATURE_MIB
        );
        Ok(Self { threads, leaf_size })
    }

    /// Prove all leaf chunks, verifying against claims independently derived from the block witnesses.
    pub fn prove(&mut self, window: &Window) -> Result<Batch> {
        let mut batch = Batch { leaf_size: self.leaf_size, ..Default::default() };
        for (index, witnesses) in window.witnesses.chunks(self.leaf_size).enumerate() {
            (|| {
                let expected = Window::claims(witnesses);
                let start = Instant::now();
                static INITIAL_THREADS: OnceLock<usize> = OnceLock::new();
                let threads = INITIAL_THREADS.get_or_init(|| {
                    ExperimentalProver::set_num_threads(self.threads);
                    ExperimentalProver::init();
                    self.threads
                });
                ensure!(
                    *threads == self.threads,
                    "leanVM's process-global pool already has {threads} configured threads"
                );
                let (claims, proof, _) = aggregate::<ExperimentalProver>(
                    &[],
                    vec![],
                    witnesses.to_vec(),
                    None,
                    OutputClaims::All,
                    aggregation::MIN_LOG_INV_RATE,
                )?;
                batch.prove_time += start.elapsed();
                let start = Instant::now();
                ensure!(
                    claims == expected && proof.verify(&expected),
                    "leanVM proof failed verification against extracted claims"
                );
                batch.verify_time += start.elapsed();
                batch.verified_ms = Some(match SystemTime::now().duration_since(UNIX_EPOCH) {
                    Ok(time) => time.as_millis() as i128,
                    Err(error) => -(error.duration().as_millis() as i128),
                });
                batch.leaves.push(Leaf { claims: expected.to_bytes(), proof: proof.to_bytes() });
                Ok(())
            })()
            .with_context(|| {
                format!("blocks {}, proving/verifying leaf {index}", window.range())
            })?;
        }
        batch.peak_rss_bytes = Batch::peak_rss()?;
        Ok(batch)
    }
}

/// A verified proof and its serialized public claims.
#[derive(Debug)]
pub struct Leaf {
    /// leanVM public claims bytes.
    pub claims: Vec<u8>,
    /// leanVM proof bytes.
    pub proof: Vec<u8>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Manifest {
    blocks: Vec<BlockId>,
    leaf_size: usize,
    leaves: usize,
}

/// Verified leaves and measurement data from processing one window.
#[derive(Debug, Default)]
pub struct Batch {
    /// Leaves in partition order.
    pub leaves: Vec<Leaf>,
    leaf_size: usize,
    prove_time: Duration,
    verify_time: Duration,
    peak_rss_bytes: u64,
    verified_ms: Option<i128>,
}

impl Batch {
    const MANIFEST: &str = "window.json";

    /// Proof bytes to share across the transactions in the window.
    pub fn proof_bytes(&self) -> usize {
        self.leaves.iter().map(|leaf| leaf.proof.len()).sum()
    }

    /// Claims bytes, separate from proof bytes.
    pub fn claims_bytes(&self) -> usize {
        self.leaves.iter().map(|leaf| leaf.claims.len()).sum()
    }

    /// Signed time difference; clock skew can make this negative.
    pub fn lag(verified_ms: i128, block_ms: u64) -> i128 {
        verified_ms - i128::from(block_ms)
    }

    /// Time between the window's last block and its last verified proof, if any.
    pub fn lag_ms(&self, block_ms: u64) -> Option<i128> {
        self.verified_ms.map(|verified| Self::lag(verified, block_ms))
    }

    /// Format one line of window metrics.
    pub fn metrics(&self, window: &Window) -> String {
        format!(
            "blocks={} transactions={} signatures={} signature_bytes={} proof_bytes={} claims_bytes={} prove_ms={:.3} verify_ms={:.3} peak_rss_bytes={}",
            window.range(),
            window.transactions,
            window.witnesses.len(),
            window.signature_bytes(),
            self.proof_bytes(),
            self.claims_bytes(),
            self.prove_time.as_secs_f64() * 1000.0,
            self.verify_time.as_secs_f64() * 1000.0,
            self.peak_rss_bytes
        )
    }

    fn peak_rss() -> Result<u64> {
        // SAFETY: getrusage writes a rusage to the supplied storage on success.
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error()).context("reading process peak RSS");
        }
        // SAFETY: getrusage succeeded and initialized the object.
        let usage = unsafe { usage.assume_init() };
        let raw = u64::try_from(usage.ru_maxrss)?;
        Ok(if cfg!(target_os = "macos") { raw } else { raw * 1024 })
    }

    /// Write a new window directory; never overwrite an existing result.
    pub fn store(&self, window: &Window, root: &Path) -> Result<()> {
        let manifest = Manifest {
            blocks: window.blocks.clone(),
            leaf_size: self.leaf_size,
            leaves: self.leaves.len(),
        };
        let dir = root.join(window.range());
        (|| -> Result<()> {
            fs::create_dir_all(root)?;
            fs::create_dir(&dir)?;
            for (index, leaf) in self.leaves.iter().enumerate() {
                fs::write(dir.join(format!("{index}.proof")), &leaf.proof)?;
                fs::write(dir.join(format!("{index}.claims")), &leaf.claims)?;
            }
            fs::write(dir.join(Self::MANIFEST), serde_json::to_vec_pretty(&manifest)?)?;
            Ok(())
        })()
        .with_context(|| format!("storing window {}", dir.display()))
    }

    /// Verify one serialized proof against its serialized claims.
    pub fn verify_leaf(proof: &[u8], claims: &[u8]) -> Result<()> {
        let proof = AggregateProof::from_bytes(proof).context("invalid leanVM proof encoding")?;
        let claims =
            AggregateClaims::from_bytes(claims).context("invalid leanVM claims encoding")?;
        ensure!(proof.verify(&claims), "leanVM proof failed verification");
        Ok(())
    }

    /// Verify all leaf proofs, optionally checking full coverage against canonical L2 blocks.
    pub fn verify_dir(root: &Path, rpc: Option<&Rpc>) -> Result<usize> {
        let mut total = 0;
        for entry in fs::read_dir(root).with_context(|| format!("reading {}", root.display()))? {
            let dir = entry?.path();
            total += Self::verify_window(&dir, rpc)
                .with_context(|| format!("verifying window {}", dir.display()))?;
        }
        Ok(total)
    }

    fn verify_window(dir: &Path, rpc: Option<&Rpc>) -> Result<usize> {
        let manifest: Manifest = serde_json::from_slice(&fs::read(dir.join(Self::MANIFEST))?)?;
        ensure!(!manifest.blocks.is_empty() && manifest.leaf_size > 0, "invalid window manifest");
        ensure!(
            manifest
                .blocks
                .windows(2)
                .all(|pair| pair[0].number.checked_add(1) == Some(pair[1].number)),
            "non-consecutive blocks in manifest"
        );
        let files = fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
        ensure!(
            manifest.leaves.checked_mul(2).and_then(|n| n.checked_add(1)) == Some(files.len()),
            "unexpected proof directory contents"
        );
        let from_chain = if let Some(rpc) = rpc {
            let mut window = Window::default();
            let mut previous = None;
            for id in &manifest.blocks {
                let header = rpc.header(id.number)?;
                ensure!(header.id == *id, "stored hash differs from canonical block {}", id.number);
                if let Some(parent) = previous {
                    ensure!(
                        parent == header.parent_hash,
                        "discontinuous block history at {}",
                        id.number
                    );
                }
                previous = Some(id.hash);
                window.push(rpc, &header)?;
            }
            Some(window)
        } else {
            None
        };
        let mut expected =
            from_chain.as_ref().map(|window| window.witnesses.chunks(manifest.leaf_size));
        if let Some(expected) = &expected {
            ensure!(
                expected.len() == manifest.leaves,
                "leaf count differs from recomputed chain claims"
            );
        }
        for index in 0..manifest.leaves {
            let claims = fs::read(dir.join(format!("{index}.claims")))?;
            let proof = fs::read(dir.join(format!("{index}.proof")))?;
            if let Some(expected) = &mut expected {
                let witnesses = expected.next().context("missing chain claims for leaf")?;
                if Window::claims(witnesses).to_bytes() != claims {
                    bail!("leaf {index} claims differ from canonical chain claims");
                }
            }
            Self::verify_leaf(&proof, &claims).with_context(|| format!("leaf {index}"))?;
        }
        Ok(manifest.leaves)
    }
}

#[cfg(test)]
mod tests {
    use alloy_eips::Encodable2718;
    use alloy_primitives::Bytes;
    use alloy_signer::SignerSync;
    use alloy_signer_local::PrivateKeySigner;
    use base_common_consensus::{TxBase, TxBaseAccountConfig, TxBaseAccountOwner};
    use base_common_pq::{PqScheme, PqSigner};

    use super::*;

    fn auth_blob(signer: &PqSigner, hash: B256) -> Bytes {
        [signer.scheme().authenticator().as_slice(), signer.public_key(), &signer.sign(&hash)]
            .concat()
            .into()
    }

    #[test]
    fn extracts_sender_and_named_payer_and_ignores_other_schemes() -> Result<()> {
        let sphincs = PqSigner::from_seed(PqScheme::LeanSphincs, [42; 32]);
        let falcon = PqSigner::from_seed(PqScheme::Falcon512, [43; 32]);
        let k1 = PrivateKeySigner::from_bytes(&B256::repeat_byte(44))?;
        let sender_tx = TxBase { sender: Some(sphincs.address()), ..Default::default() };
        let sender_hash = sender_tx.sender_signature_hash();
        let sender_auth = auth_blob(&sphincs, sender_hash);
        let sender_sig = sender_auth.slice(sender_auth.len() - SIG_SIZE..);
        let sender_tx = TxBaseSigned::new(sender_tx, sender_auth, Bytes::new());
        let payer_tx = TxBase { payer: Some(sphincs.address()), ..Default::default() };
        let payer_hash = payer_tx.payer_signature_hash(k1.address());
        let k1_sig = k1.sign_hash_sync(&payer_tx.sender_signature_hash())?;
        let payer_tx =
            TxBaseSigned::new(payer_tx, k1_sig.as_bytes().into(), auth_blob(&sphincs, payer_hash));
        let falcon_tx = TxBase { sender: Some(falcon.address()), ..Default::default() };
        let falcon_auth = auth_blob(&falcon, falcon_tx.sender_signature_hash());
        let falcon_tx = TxBaseSigned::new(falcon_tx, falcon_auth, Bytes::new());
        let k1_tx = TxBase::default();
        let k1_sig = k1.sign_hash_sync(&k1_tx.sender_signature_hash())?;
        let k1_tx = TxBaseSigned::new(k1_tx, k1_sig.as_bytes().into(), Bytes::new());

        let mut window = Window::default();
        for tx in [sender_tx, payer_tx, falcon_tx, k1_tx] {
            window.extract(&tx.encoded_2718())?;
        }
        assert_eq!(window.transactions, 4);
        assert_eq!(window.affected_transactions, 2);
        assert_eq!(window.witnesses.len(), 2);
        for (witness, digest) in window.witnesses.iter().zip([sender_hash, payer_hash]) {
            assert_eq!(witness.0.to_bytes(), sphincs.public_key());
            assert_eq!(witness.1, digest.0);
            assert!(PqScheme::LeanSphincs.verify(
                sphincs.public_key(),
                &digest,
                &witness.2.to_bytes()
            ));
        }
        assert_eq!(window.witnesses[0].2.to_bytes().as_slice(), sender_sig.as_ref());
        Ok(())
    }

    #[test]
    fn configurable_owner_proof_round_trip_and_empty_window() -> Result<()> {
        let signer = PqSigner::from_seed(PqScheme::LeanSphincs, [45; 32]);
        let config = TxBaseAccountConfig {
            salt: B256::ZERO,
            version: 0,
            threshold: 1,
            owners: vec![TxBaseAccountOwner { owner: signer.address(), weight: 1 }],
        };
        let account = config.account();
        let tx = TxBase { sender: Some(account), ..Default::default() };
        let digest = config.owner_digest(tx.sender_signature_hash(), account);
        let auth = auth_blob(&signer, digest);
        let tx =
            TxBaseSigned::new(tx, TxBaseConfigAuth::encode(&config, &[&auth]).into(), Bytes::new());
        let mut window = Window::default();
        window.extract(&tx.encoded_2718())?;
        assert_eq!(window.witnesses.len(), 1);
        assert_eq!(window.witnesses[0].1, digest.0);
        assert!(PqScheme::LeanSphincs.verify(
            signer.public_key(),
            &digest,
            &window.witnesses[0].2.to_bytes()
        ));
        let mut prover = Prover::new(1, 2, 1024)?;
        assert!(prover.prove(&Window::default())?.leaves.is_empty());
        let tx = TxBase { sender: Some(account), nonce_sequence: 1, ..Default::default() };
        let auth = auth_blob(&signer, config.owner_digest(tx.sender_signature_hash(), account));
        let tx =
            TxBaseSigned::new(tx, TxBaseConfigAuth::encode(&config, &[&auth]).into(), Bytes::new());
        window.extract(&tx.encoded_2718())?;
        let batch = prover.prove(&window)?;
        assert_eq!(batch.leaves.len(), 1, "two signatures in one leaf");
        let output = tempfile::tempdir()?;
        window.blocks.push(BlockId { number: 8, hash: B256::ZERO });
        batch.store(&window, output.path())?;
        assert_eq!(Batch::verify_dir(output.path(), None)?, 1);
        let leaf = &batch.leaves[0];
        let mut changed = AggregateClaims::from_bytes(&leaf.claims).unwrap();
        assert_eq!(changed.num_signature_claims(), 2);
        changed.lean_sphincs[0].1[0] ^= 1;
        assert!(Batch::verify_leaf(&leaf.proof, &changed.to_bytes()).is_err());
        eprintln!("synthetic: {}", batch.metrics(&window));
        let split = Prover::new(1, 2, 523)?.prove(&window)?;
        assert_eq!(split.leaves.len(), 2, "memory estimate forces one signature per leaf");
        Ok(())
    }
}
