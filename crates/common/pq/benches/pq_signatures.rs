//! Benchmarks comparing the alternative signature schemes with secp256k1.
//!
//! secp256k1 recovery uses the same call Base transactions use for sender recovery, so the
//! `*/verify` numbers are directly comparable with `secp256k1/recover`.

use std::hint::black_box;

use alloy_consensus::crypto::secp256k1::{recover_signer, sign_message};
use alloy_primitives::B256;
use base_common_pq::{EpochCertificate, EpochXmss, MlKem768, PqScheme, PqSigner};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};

const SEED: [u8; 32] = [42; 32];
const MESSAGE: B256 = B256::repeat_byte(0xab);
/// Every scheme with its benchmark group name.
const SCHEMES: [(&str, PqScheme); 12] = [
    ("falcon512", PqScheme::Falcon512),
    ("leansphincs", PqScheme::LeanSphincs),
    ("slhdsa_sha2_128s", PqScheme::SlhDsaSha2128s),
    ("p521", PqScheme::P521),
    ("mldsa44", PqScheme::MlDsa44),
    ("mldsa65", PqScheme::MlDsa65),
    ("mldsa87", PqScheme::MlDsa87),
    ("slhdsa_sha2_128f", PqScheme::SlhDsaSha2128f),
    ("slhdsa_shake_128s", PqScheme::SlhDsaShake128s),
    ("slhdsa_shake_128f", PqScheme::SlhDsaShake128f),
    ("faest128s", PqScheme::Faest128s),
    ("faest128f", PqScheme::Faest128f),
];

fn secp256k1(c: &mut Criterion) {
    let secret = B256::repeat_byte(0x11);
    let signature = sign_message(secret, MESSAGE).unwrap();
    c.bench_function("secp256k1/sign", |b| {
        b.iter(|| sign_message(black_box(secret), black_box(MESSAGE)).unwrap())
    });
    c.bench_function("secp256k1/recover", |b| {
        b.iter(|| recover_signer(black_box(&signature), black_box(MESSAGE)).unwrap())
    });
}

fn pq(c: &mut Criterion) {
    for (name, scheme) in SCHEMES {
        let signer = PqSigner::from_seed(scheme, SEED);
        let signature = signer.sign(&MESSAGE);
        let mut group = c.benchmark_group(name);
        if matches!(
            scheme,
            PqScheme::LeanSphincs
                | PqScheme::SlhDsaSha2128s
                | PqScheme::SlhDsaSha2128f
                | PqScheme::SlhDsaShake128s
                | PqScheme::SlhDsaShake128f
        ) {
            group.sample_size(10);
        }
        group.bench_function("keygen", |b| {
            b.iter(|| PqSigner::from_seed(black_box(scheme), black_box(SEED)))
        });
        group.bench_function("sign", |b| b.iter(|| signer.sign(black_box(&MESSAGE))));
        group.bench_function("verify", |b| {
            b.iter(|| {
                assert!(scheme.verify(
                    black_box(signer.public_key()),
                    black_box(&MESSAGE),
                    black_box(&signature),
                ))
            })
        });
        group.finish();

        c.bench_function(&format!("address/{name}"), |b| {
            b.iter(|| scheme.address(black_box(signer.public_key())))
        });
    }
}

/// Epoch trees (section 7.1): building, signing one leaf, verifying on a certificate cache hit (the
/// cache key's fingerprint plus the leaf), and verifying uncached under each root scheme.
fn epoch(c: &mut Criterion) {
    const CHAIN_ID: u64 = 8453;
    const TIMESTAMP: u64 = 1_000;
    let mut group = c.benchmark_group("epoch_xmss");
    group.sample_size(10);
    group.bench_function("build", |b| {
        b.iter(|| EpochXmss::new(black_box(SEED), black_box(MESSAGE)))
    });
    group.finish();

    let tree = EpochXmss::new(SEED, MESSAGE);
    for (name, scheme) in SCHEMES.into_iter().filter(|(_, scheme)| scheme.certifies_epochs()) {
        let root = PqSigner::from_seed(scheme, SEED);
        let mut certificate = EpochCertificate {
            root_scheme: scheme,
            root_public_key: root.public_key().to_vec().into(),
            signature: Default::default(),
            valid_from: 0,
            valid_until: EpochCertificate::MAX_VALIDITY_SECS,
            pub_seed: tree.pub_seed(),
            epoch_root: tree.root(),
        };
        certificate.signature =
            root.sign(&certificate.digest(EpochCertificate::BLOCK_DOMAIN, CHAIN_ID)).into();
        let signature = tree.sign(&certificate, 1, &MESSAGE).unwrap();

        let mut group = c.benchmark_group(format!("epoch_xmss/{name}"));
        group.bench_function("sign", |b| {
            b.iter(|| tree.sign(black_box(&certificate), black_box(1), black_box(&MESSAGE)))
        });
        group.bench_function("verify_cached", |b| {
            b.iter(|| {
                assert!(signature.is_within_bounds(TIMESTAMP));
                black_box(signature.certificate.fingerprint());
                assert!(signature.verify_leaf(black_box(&MESSAGE)));
            })
        });
        group.bench_function("verify_uncached", |b| {
            b.iter(|| {
                assert!(signature.verify(
                    EpochCertificate::BLOCK_DOMAIN,
                    CHAIN_ID,
                    TIMESTAMP,
                    black_box(&MESSAGE)
                ))
            })
        });
        group.finish();
    }
}

/// Direct block (and handshake) signing (section 7) with the signer the sequencer builds: the
/// SLH-DSA-128 sets on one thread and on [`PqSigner::DEFAULT_SIGN_THREADS`] (with the `mach205`
/// feature, a persistent pool with cached top hypertree layers; without it, `slh-dsa` on one thread
/// either way), and ML-DSA, which ignores the thread count.
fn block_signing(c: &mut Criterion) {
    let mut group = c.benchmark_group("block_sign");
    for (name, scheme) in SCHEMES {
        let thread_counts: &[usize] = if scheme.is_slh_dsa() {
            &[1, PqSigner::DEFAULT_SIGN_THREADS]
        } else if matches!(scheme, PqScheme::MlDsa44 | PqScheme::MlDsa65 | PqScheme::MlDsa87) {
            &[1]
        } else {
            continue;
        };
        for &threads in thread_counts {
            let signer = PqSigner::from_seed_with_threads(scheme, SEED, threads);
            group.bench_function(format!("{name}/threads_{threads}"), |b| {
                b.iter(|| signer.sign(black_box(&MESSAGE)))
            });
        }
    }
    group.finish();
}

/// ML-KEM-768 (section 7.2): the post-quantum key exchange run once per `/base/pq-transport/2`
/// connection.
fn ml_kem_768(c: &mut Criterion) {
    let (_, encapsulation_key) = MlKem768::generate();
    let mut group = c.benchmark_group("ml_kem_768");
    group.bench_function("keygen", |b| b.iter(MlKem768::generate));
    group.bench_function("encapsulate", |b| {
        b.iter(|| MlKem768::encapsulate(black_box(&encapsulation_key)).unwrap())
    });
    // A decapsulation key decapsulates once, so each iteration sets up a fresh exchange.
    group.bench_function("decapsulate", |b| {
        b.iter_batched(
            || {
                let (decapsulation_key, encapsulation_key) = MlKem768::generate();
                let (ciphertext, _) = MlKem768::encapsulate(&encapsulation_key).unwrap();
                (decapsulation_key, ciphertext)
            },
            |(decapsulation_key, ciphertext)| {
                decapsulation_key.decapsulate(black_box(&ciphertext)).unwrap()
            },
            BatchSize::SmallInput,
        )
    });
    group.finish();
}

criterion_group!(benches, secp256k1, pq, epoch, block_signing, ml_kem_768);
criterion_main!(benches);
