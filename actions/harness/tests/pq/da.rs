//! Reproducible L1 data-availability measurements from the production batcher.

use alloy_consensus::{Transaction, TxReceipt};
use alloy_eips::{eip2718::Encodable2718, eip4844::BYTES_PER_BLOB};
use alloy_primitives::{Address, Bytes, keccak256};
use alloy_signer_local::PrivateKeySigner;
use base_action_harness::{BatcherConfig, L1Block};
use base_batcher_encoder::{DaType, EncoderConfig};
use base_common_consensus::TxBaseSigned;
use base_common_pq::{PqScheme, PqSigner};
use base_consensus_derive::BlobData;
use base_protocol::Frame;

use crate::env::{PqTestEnv, Transfer};

#[derive(Clone, Copy, Debug)]
enum Kind {
    Eip1559,
    BareK1,
    NamedK1,
    Falcon,
    /// A Falcon-512 sender whose key was registered in an earlier block, so its auth blob omits
    /// the key (686 bytes in place of 1,583).
    FalconRegistered,
    LeanSphincs,
    FalconPayer,
    MlDsa44,
    MlDsa65,
    MlDsa87,
    SlhDsaSha2128f,
    SlhDsaShake128s,
    SlhDsaShake128f,
    Faest128s,
    Faest128f,
}

impl Kind {
    const ALL: [Self; 15] = [
        Self::Eip1559,
        Self::BareK1,
        Self::NamedK1,
        Self::Falcon,
        Self::FalconRegistered,
        Self::LeanSphincs,
        Self::FalconPayer,
        Self::MlDsa44,
        Self::MlDsa65,
        Self::MlDsa87,
        Self::SlhDsaSha2128f,
        Self::SlhDsaShake128s,
        Self::SlhDsaShake128f,
        Self::Faest128s,
        Self::Faest128f,
    ];

    /// Registrations per block before a [`Self::FalconRegistered`] measurement.
    const REGISTRATIONS_PER_BLOCK: usize = 20;

    /// Block gas kept free beyond the transfers' declared gas, for the L1-info deposit.
    const GAS_HEADROOM: u64 = 1_000_000;

    /// The single-key sender scheme of a kind measured with
    /// [`Transfer::pq_sender_covering_auth`].
    const fn covering_scheme(self) -> Option<PqScheme> {
        match self {
            Self::MlDsa44 => Some(PqScheme::MlDsa44),
            Self::MlDsa65 => Some(PqScheme::MlDsa65),
            Self::MlDsa87 => Some(PqScheme::MlDsa87),
            Self::SlhDsaSha2128f => Some(PqScheme::SlhDsaSha2128f),
            Self::SlhDsaShake128s => Some(PqScheme::SlhDsaShake128s),
            Self::SlhDsaShake128f => Some(PqScheme::SlhDsaShake128f),
            Self::Faest128s => Some(PqScheme::Faest128s),
            Self::Faest128f => Some(PqScheme::Faest128f),
            Self::Eip1559
            | Self::BareK1
            | Self::NamedK1
            | Self::Falcon
            | Self::FalconRegistered
            | Self::LeanSphincs
            | Self::FalconPayer => None,
        }
    }

    async fn measure(self, n: usize) -> Option<f64> {
        let batcher = BatcherConfig::default();
        let chain_id = PqTestEnv::config(Some(0), &batcher).l2_chain_id.id();
        let registrar = PrivateKeySigner::from_bytes(&keccak256([5u8])).unwrap();
        let mut funded = vec![registrar.address()];
        let mut registrations = Vec::new();
        let mut txs = Vec::new();
        for i in 0..n {
            let seed = |domain| keccak256([domain, i as u8]);
            let k1 = PrivateKeySigner::from_bytes(&seed(1)).unwrap();
            let recipient = Address::from_slice(&seed(2)[12..]);
            let transfer = Transfer::new(chain_id, recipient);
            if let Some(scheme) = self.covering_scheme() {
                let pq = PqSigner::from_seed(scheme, seed(3).0);
                funded.push(pq.address());
                txs.push(transfer.pq_sender_covering_auth(&pq));
                continue;
            }
            match self {
                Self::Falcon | Self::LeanSphincs => {
                    let scheme = if matches!(self, Self::Falcon) {
                        PqScheme::Falcon512
                    } else {
                        PqScheme::LeanSphincs
                    };
                    let pq = PqSigner::from_seed(scheme, seed(3).0);
                    funded.push(pq.address());
                    txs.push(transfer.pq_sender(&pq));
                }
                Self::FalconRegistered => {
                    let pq = PqSigner::from_seed(PqScheme::Falcon512, seed(3).0);
                    funded.push(pq.address());
                    registrations.push(transfer.register_key(&registrar, i as u64, &pq));
                    txs.push(transfer.key_omitted_sender(&pq));
                }
                _ => {
                    funded.push(k1.address());
                    txs.push(match self {
                        Self::Eip1559 => transfer.eip1559_transfer(&k1),
                        Self::BareK1 => transfer.k1_sender(&k1, false),
                        Self::NamedK1 => transfer.k1_sender(&k1, true),
                        Self::FalconPayer => {
                            let payer = PqSigner::from_seed(PqScheme::Falcon512, seed(4).0);
                            funded.push(payer.address());
                            transfer.sponsored(&k1, &payer)
                        }
                        _ => unreachable!(),
                    });
                }
            }
        }
        let raw: usize = txs.iter().map(Encodable2718::encode_2718_len).sum();
        // Everest blocks are filled by declared gas, which the batch does not carry: raise the
        // block gas limit so all N transfers fit one block.
        let declared: u64 = txs.iter().map(Transaction::gas_limit).sum();
        for da_type in [DaType::Blob, DaType::Calldata] {
            let batcher = BatcherConfig {
                encoder: EncoderConfig { da_type, ..Default::default() },
                ..Default::default()
            };
            let mut config = PqTestEnv::config(Some(0), &batcher);
            let system_config = config.genesis.system_config.as_mut().unwrap();
            system_config.gas_limit = system_config.gas_limit.max(declared + Self::GAS_HEADROOM);
            let mut env = PqTestEnv::from_config(config, funded.iter().copied(), batcher);
            for chunk in registrations.chunks(Self::REGISTRATIONS_PER_BLOCK) {
                let block = env.sequencer.build_next_block_with_transactions(chunk.to_vec()).await;
                let receipts = env.user_receipts(&block);
                assert_eq!(receipts.len(), chunk.len());
                assert!(receipts.iter().all(|(receipt, _)| receipt.status()));
                env.derive(block).await;
            }
            let block = env.sequencer.build_next_block_with_transactions(txs.clone()).await;
            let receipts = env.user_receipts(&block);
            assert_eq!(receipts.len(), n);
            assert!(receipts.iter().all(|(receipt, _)| receipt.status()));
            env.derive(block).await;
            let (frame_bytes, posted_bytes) = Self::posted_bytes(env.harness.l1.tip());
            let per_tx = frame_bytes as f64 / n as f64;
            let raw_per_tx = raw as f64 / n as f64;
            let ratio = frame_bytes as f64 / raw as f64;
            let usable = EncoderConfig::MAX_BLOB_FRAME_SIZE - Frame::ENCODED_OVERHEAD;
            let tx_per_blob = usable as f64 / per_tx;
            let blobs_per_thousand = 1000.0 / tx_per_blob;
            println!(
                "| {self:?} | {da_type:?} | {n} | {raw_per_tx:.2} | {frame_bytes} | {posted_bytes} | {per_tx:.2} | {ratio:.4} | {tx_per_blob:.2} | {blobs_per_thousand:.2} |"
            );
        }
        if n != 100 || !matches!(self, Self::Falcon | Self::LeanSphincs) {
            return None;
        }
        const AUTHENTICATOR_BYTES: usize = 20;
        let mean_without_key_or_signature = txs
            .iter()
            .map(|tx| {
                let signed = tx.as_base_tx().unwrap();
                let auth = signed.sender_auth();
                let stripped_auth = if matches!(self, Self::Falcon) {
                    [
                        &auth[..AUTHENTICATOR_BYTES],
                        &auth[AUTHENTICATOR_BYTES + PqScheme::Falcon512.public_key_len()..],
                    ]
                    .concat()
                } else {
                    auth[..AUTHENTICATOR_BYTES + PqScheme::LeanSphincs.public_key_len()].to_vec()
                };
                TxBaseSigned::new(signed.tx().clone(), stripped_auth.into(), Bytes::new())
                    .encode_2718_len()
            })
            .sum::<usize>() as f64
            / n as f64;
        Some(mean_without_key_or_signature)
    }

    fn posted_bytes(block: &L1Block) -> (usize, usize) {
        let calldata =
            block.transactions.iter().map(|tx| tx.input().clone()).filter(|data| !data.is_empty());
        let blobs = block.blob_sidecars.iter().map(|(_, blob)| {
            BlobData { data: Some(Bytes::copy_from_slice(blob.as_slice())), calldata: None }
                .decode()
                .unwrap()
        });
        let mut compressed = 0;
        let mut posted = block.blob_sidecars.len() * BYTES_PER_BLOB;
        for data in calldata {
            posted += data.len();
            compressed += Frame::parse_frames(&data)
                .unwrap()
                .iter()
                .map(|frame| frame.data.len())
                .sum::<usize>();
        }
        for data in blobs {
            compressed += Frame::parse_frames(&data)
                .unwrap()
                .iter()
                .map(|frame| frame.data.len())
                .sum::<usize>();
        }
        assert!(compressed > 0);
        (compressed, posted)
    }
}

fn print_table_header() {
    println!("Single batches (no span mode), default Brotli 9; blob default, also calldata.");
    println!(
        "Physical blob: {BYTES_PER_BLOB} bytes (EIP-4844); usable compressed frame data: {} bytes (OP blob encoding, derivation prefix and one frame header). Blob projections assume continuous packing, not per-batch rounding.",
        EncoderConfig::MAX_BLOB_FRAME_SIZE - Frame::ENCODED_OVERHEAD
    );
    println!(
        "FalconRegistered rows measure only the batch of the transfer block; the registrations are posted in earlier batches."
    );
    println!(
        "| Kind | DA | N | Raw B/tx | Frame data B | Physical posted B | Frame data B/tx | Frame/raw | Tx/blob | Blobs/1k tx |"
    );
    println!("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
}

/// Full-form against key-omitted Falcon-512 transfers only: no leanSPHINCS signing, so it is
/// quick enough for a debug build.
#[tokio::test]
#[ignore = "prints a DA measurement table; run with --nocapture"]
async fn measure_registered_falcon_da() {
    print_table_header();
    for kind in [Kind::Falcon, Kind::FalconRegistered] {
        for n in [1, 10, 100] {
            kind.measure(n).await;
        }
    }
}

/// FAEST-128s and FAEST-128f transfers only, to refresh their rows without leanSPHINCS signing.
#[tokio::test]
#[ignore = "prints a DA measurement table; run with --nocapture"]
async fn measure_faest_da() {
    print_table_header();
    for kind in [Kind::Faest128s, Kind::Faest128f] {
        for n in [1, 10, 100] {
            kind.measure(n).await;
        }
    }
}

#[tokio::test]
#[ignore = "generates 111 distinct leanSPHINCS signatures; run in release to measure DA"]
async fn measure_pq_da() {
    print_table_header();
    let mut computed = Vec::new();
    for kind in Kind::ALL {
        for n in [1, 10, 100] {
            if let Some(stripped_mean) = kind.measure(n).await {
                computed.push((kind, stripped_mean));
            }
        }
    }
    println!("\nComputed (not posted): raw transaction lengths, before compression or framing.");
    println!(
        "| Hypothesis | N | Tx bytes without removed field | Proof bytes | Total bytes | Bytes/tx |"
    );
    println!("| --- | ---: | ---: | ---: | ---: | ---: |");
    const LEAN_PROOF_BYTES: f64 = 290_000.0;
    for (kind, stripped_mean) in computed {
        match kind {
            Kind::Falcon => println!(
                "| Falcon, registered keys | 100 | {stripped_mean:.2} | 0 | {:.0} | {stripped_mean:.2} |",
                stripped_mean * 100.0
            ),
            Kind::LeanSphincs => {
                for n in [100, 1_000, 10_000] {
                    let total = stripped_mean * f64::from(n) + LEAN_PROOF_BYTES;
                    println!(
                        "| leanSPHINCS, shared proof | {n} | {stripped_mean:.2} | {LEAN_PROOF_BYTES:.0} | {total:.0} | {:.2} |",
                        total / f64::from(n)
                    );
                }
            }
            _ => unreachable!("only Falcon and leanSPHINCS have projections"),
        }
    }
}
