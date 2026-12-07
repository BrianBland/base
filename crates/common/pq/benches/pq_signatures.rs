//! Benchmarks comparing the alternative signature schemes with secp256k1.
//!
//! secp256k1 recovery uses the same call Base transactions use for sender recovery, so the
//! `*/verify` numbers are directly comparable with `secp256k1/recover`.

use std::hint::black_box;

use alloy_consensus::crypto::secp256k1::{recover_signer, sign_message};
use alloy_primitives::B256;
use base_common_pq::{PqScheme, PqSigner};
use criterion::{Criterion, criterion_group, criterion_main};

const SEED: [u8; 32] = [42; 32];
const MESSAGE: B256 = B256::repeat_byte(0xab);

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
    for (name, scheme) in [
        ("falcon512", PqScheme::Falcon512),
        ("leansphincs", PqScheme::LeanSphincs),
        ("slhdsa_sha2_128s", PqScheme::SlhDsaSha2128s),
        ("p521", PqScheme::P521),
    ] {
        let signer = PqSigner::from_seed(scheme, SEED);
        let signature = signer.sign(&MESSAGE);
        let mut group = c.benchmark_group(name);
        if matches!(scheme, PqScheme::LeanSphincs | PqScheme::SlhDsaSha2128s) {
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

criterion_group!(benches, secp256k1, pq);
criterion_main!(benches);
