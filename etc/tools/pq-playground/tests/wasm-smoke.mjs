// Loads the built module in node and exercises key generation, signing, verification and transaction building
// for both post-quantum schemes. Usage: node etc/tools/pq-playground/tests/wasm-smoke.mjs [path/to/module.wasm]
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { arch, cpus, platform } from 'node:os';
import { fileURLToPath } from 'node:url';

import { PlaygroundWasm, randomHex } from '../static/playground-wasm.js';

const modulePath = process.argv[2] ?? fileURLToPath(new URL('../dist/pq_playground.wasm', import.meta.url));
const playground = await PlaygroundWasm.fromBytes(await readFile(modulePath));

function timed(fn) {
  const start = performance.now();
  const result = fn();
  return [result, performance.now() - start];
}

const expected = {
  falcon512: { publicKey: 897, signature: 666, authBlob: 1583, precompileInput: 1595 },
  leansphincs: { publicKey: 32, signature: 7740, authBlob: 7792, precompileInput: 7804 },
  secp256k1: { publicKey: 33, signature: 65, authBlob: 65 },
};
const recipient = '0x3333333333333333333333333333333333333333';
const hash = randomHex(32);

console.log(`machine: ${cpus()[0].model}, ${platform()} ${arch()}, node ${process.version}`);
for (const [scheme, sizes] of Object.entries(expected)) {
  const [key, keygenMs] = timed(() => playground.call('key_from_seed', { scheme, seed: randomHex(32) }));
  assert.equal(key.scheme, scheme);
  assert.equal(key.public_key_len, sizes.publicKey);
  assert.match(key.address, /^0x[0-9a-f]{40}$/);

  const [signed, signMs] = timed(() => playground.call('sign', { key: key.key, hash }));
  assert.equal(signed.signature_len, sizes.signature);
  const [verified, verifyMs] = timed(() => playground.call('verify', { key: key.key, hash, signature: signed.signature }));
  assert.equal(verified.valid, true);
  const corrupted = signed.signature.slice(0, 10) + (signed.signature[10] === '0' ? '1' : '0') + signed.signature.slice(11);
  assert.equal(playground.call('verify', { key: key.key, hash, signature: corrupted }).valid, false);

  const tx = { chain_id: 84538453, nonce: 0, max_fee_per_gas: 2000000000, max_priority_fee_per_gas: 1000000, calls: [{ to: recipient, value: '0x1' }] };
  const [baseTx, txMs] = timed(() => playground.call('base_tx', { key: key.key, tx }));
  assert.equal(baseTx.raw.slice(0, 4), '0x79');
  assert.equal(baseTx.sender.toLowerCase(), key.address.toLowerCase());
  assert.equal(baseTx.sender_auth_len, sizes.authBlob);
  assert.ok(baseTx.gas_limit >= baseTx.intrinsic_gas);

  if (sizes.precompileInput) {
    const input = playground.call('precompile_input', { key: key.key, hash });
    assert.equal(input.input_len, sizes.precompileInput);
  }
  console.log(
    `${scheme.padEnd(12)} keygen ${keygenMs.toFixed(1)} ms, sign ${signMs.toFixed(1)} ms, verify ${verifyMs.toFixed(1)} ms, ` +
      `base tx ${txMs.toFixed(1)} ms (${baseTx.raw_len} bytes, intrinsic gas ${baseTx.intrinsic_gas})`,
  );
}

assert.throws(() => playground.call('sign', { key: 99, hash }), /unknown key 99/);
const derived = playground.call('key_from_mnemonic', { mnemonic: 'test test test test test test test test test test test junk', index: 0 });
assert.equal(derived.address, '0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266');

// A recovery's body is fixed before the proof, and the transaction built with the proof is that body.
const recovery = {
  chain_id: 84538453, account: derived.address, nonce: 3, max_fee_per_gas: 2000000000, max_priority_fee_per_gas: 1000000,
  owner: '0x5b38da6a701c568545dcfcb03fcb875f56beddc4',
};
const committed = playground.call('recovery_tx', { tx: recovery });
assert.match(committed.new_owner, /^0x[0-9a-f]{64}$/);
assert.equal(committed.body.nonce, 3);
assert.equal(committed.raw, null);
const withProof = playground.call('recovery_tx', { tx: { ...recovery, proof: `0x01${'00'.repeat(100)}` } });
assert.equal(withProof.sender_signature_hash, committed.sender_signature_hash);
assert.equal(withProof.new_owner, committed.new_owner);
assert.equal(withProof.raw.slice(0, 4), '0x79');
assert.notEqual(playground.call('recovery_tx', { tx: { ...recovery, nonce: 4 } }).new_owner, committed.new_owner);
console.log('wasm smoke test passed');
