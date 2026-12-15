//! Benchmarks successful Zenith precompile calls and hashing their PQ input sizes.

use std::hint::black_box;

use alloy_primitives::{B256, hex, keccak256};
use base_common_genesis::BaseUpgrade;
use base_common_pq::{PqScheme, PqSigner};
use base_common_precompiles::BasePrecompiles;
use criterion::{Criterion, criterion_group, criterion_main};
use k256::ecdsa::SigningKey;
use revm::precompile::{secp256k1, secp256r1};

fn verify(c: &mut Criterion) {
    const DIGEST: B256 = B256::repeat_byte(0xab);
    let set = BasePrecompiles::new_with_spec(BaseUpgrade::Zenith).precompiles();
    let key = SigningKey::from_slice(&[7; 32]).unwrap();
    let (signature, recovery) = key.sign_prehash_recoverable(DIGEST.as_slice()).unwrap();
    let mut ec_input = [0; 128];
    ec_input[..32].copy_from_slice(DIGEST.as_slice());
    ec_input[63] = 27 + recovery.to_byte();
    ec_input[64..].copy_from_slice(&signature.to_bytes());

    // The first valid vector in revm's RIP-7212 tests (from daimo-eth/p256-verifier).
    let p256_input = hex!(
        "4cee90eb86eaa050036147a12d49004b6b9c72bd725d39d4785011fe190f0b4d"
        "a73bd4903f0ce3b639bbbf6e8e80d16931ff4bcf5993d58468e8fb19086e8cac"
        "36dbcd03009df8c59286b162af3bd7fcc0450c9aa81be5d10d312af6c66b1d60"
        "4aebd3099c618202fcfe16ae7770b0c49ab5eadf74b754204a3bb6060e44eff3"
        "7618b065f9832de4ca6ca971a7a1adc826d0f7c00181a5fb2ddf79ae00b4e10e"
    );
    let mut group = c.benchmark_group("zenith_verify");
    for (name, address, input) in [
        ("ecrecover", secp256k1::ECRECOVER.address(), ec_input.as_slice()),
        ("p256verify", secp256r1::P256VERIFY_OSAKA.address(), p256_input.as_slice()),
    ] {
        let precompile = set.get(address).unwrap();
        assert_eq!(precompile.execute(input, u64::MAX, 0).unwrap().bytes.len(), 32);
        group.bench_function(name, |b| {
            b.iter(|| precompile.execute(black_box(input), u64::MAX, 0).unwrap())
        });
    }

    let mut hashed_lens = Vec::new();
    for (scheme, name, len) in [
        (PqScheme::Falcon512, "falcon512_verify", 1595),
        (PqScheme::LeanSphincs, "leansphincs_verify", 7804),
        (PqScheme::SlhDsaSha2128s, "slhdsa_sha2_128s_verify", 7920),
        (PqScheme::P521, "p521_verify", 231),
        (PqScheme::MlDsa44, "mldsa44_verify", 3764),
        (PqScheme::MlDsa65, "mldsa65_verify", 5293),
        (PqScheme::MlDsa87, "mldsa87_verify", 7251),
        (PqScheme::SlhDsaSha2128f, "slhdsa_sha2_128f_verify", 17152),
        (PqScheme::SlhDsaShake128s, "slhdsa_shake_128s_verify", 7920),
        (PqScheme::SlhDsaShake128f, "slhdsa_shake_128f_verify", 17152),
        (PqScheme::Faest128s, "faest128s_verify", 4570),
        (PqScheme::Faest128f, "faest128f_verify", 5988),
    ] {
        let signer = PqSigner::from_seed(scheme, [42; 32]);
        let signature = signer.sign(&DIGEST);
        let input = [DIGEST.as_slice(), signer.public_key(), &signature].concat();
        assert_eq!(input.len(), len);
        let precompile = set.get(&scheme.authenticator()).unwrap();
        assert_eq!(
            precompile.execute(&input, u64::MAX, 0).unwrap().bytes.as_ref(),
            B256::with_last_byte(1).as_slice(),
        );
        group.bench_function(name, |b| {
            b.iter(|| precompile.execute(black_box(input.as_slice()), u64::MAX, 0).unwrap())
        });
        if !hashed_lens.contains(&len) {
            hashed_lens.push(len);
            group.bench_function(format!("keccak256_{len}"), |b| {
                b.iter(|| keccak256(black_box(input.as_slice())))
            });
        }
    }
    group.finish();
}

criterion_group!(benches, verify);
criterion_main!(benches);
