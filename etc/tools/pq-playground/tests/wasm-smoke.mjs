// Loads the built module in node and exercises key generation, signing, verification and transaction building
// for every scheme the module lists, and an M-of-N configurable-account transaction. Usage: node etc/tools/pq-playground/tests/wasm-smoke.mjs [path/to/module.wasm]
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

// Spec sections 2, 3 and 5. Every scheme the module lists must appear here.
const expected = {
  secp256k1: { publicKey: 33, signature: 65, authBlob: 65 },
  falcon512: { publicKey: 897, signature: 666, authBlob: 1583, precompileInput: 1595 },
  leansphincs: { publicKey: 32, signature: 7740, authBlob: 7792, precompileInput: 7804 },
  'slh-dsa-sha2-128s': { publicKey: 32, signature: 7856, authBlob: 7908, precompileInput: 7920 },
  p521: { publicKey: 67, signature: 132, authBlob: 219, precompileInput: 231 },
};
const recipient = '0x3333333333333333333333333333333333333333';
const hash = randomHex(32);

console.log(`machine: ${cpus()[0].model}, ${platform()} ${arch()}, node ${process.version}`);
const schemes = playground.call('schemes');
assert.ok(playground.call('new_account_gas') > 0);
assert.deepEqual(schemes.map((info) => info.scheme).sort(), Object.keys(expected).sort());
assert.match(schemes.find((info) => info.scheme === 'p521').label, /not post-quantum/);
const keys = {};
for (const { scheme, label, public_key_len, signature_len } of schemes) {
  const sizes = expected[scheme];
  assert.equal(public_key_len, sizes.publicKey, label);
  assert.equal(signature_len, sizes.signature, label);
  const [key, keygenMs] = timed(() => playground.call('key_from_seed', { scheme, seed: randomHex(32) }));
  assert.equal(key.scheme, scheme);
  assert.equal(key.public_key_len, sizes.publicKey);
  assert.match(key.address, /^0x[0-9a-f]{40}$/);
  keys[scheme] = key;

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
    `${scheme.padEnd(18)} keygen ${keygenMs.toFixed(1)} ms, sign ${signMs.toFixed(1)} ms, verify ${verifyMs.toFixed(1)} ms, ` +
      `base tx ${txMs.toFixed(1)} ms (${baseTx.raw_len} bytes, intrinsic gas ${baseTx.intrinsic_gas})`,
  );
}

// The Falcon-512 key registry: the registration call, then a signature-only transfer 897 bytes smaller.
const registration = playground.call('key_registration', { key: keys.falcon512.key });
assert.equal(registration.register.to.toLowerCase(), '0x813000000000000000000000000000000000aa05');
assert.equal(registration.lookup.to, registration.register.to);
assert.ok(registration.register_execution_gas > 0);
const transfer = { chain_id: 84538453, nonce: 1, max_fee_per_gas: 2000000000, max_priority_fee_per_gas: 1000000, calls: [{ to: recipient, value: '0x1' }] };
const registerTx = playground.call('base_tx', {
  key: keys.falcon512.key, tx: { ...transfer, nonce: 0, calls: [registration.register], execution_gas: registration.register_execution_gas },
});
assert.ok(registerTx.gas_limit >= registerTx.intrinsic_gas + registration.register_execution_gas);
const [omitted, omittedMs] = timed(() => playground.call('base_tx', { key: keys.falcon512.key, tx: transfer, omit_key: true }));
const full = playground.call('base_tx', { key: keys.falcon512.key, tx: transfer });
assert.equal(omitted.sender_auth_len, 686);
assert.equal(full.raw_len - omitted.raw_len, 897);
assert.ok(omitted.intrinsic_gas < full.intrinsic_gas);
assert.throws(() => playground.call('key_registration', { key: keys.p521.key }), /P521/);
console.log(
  `falcon512 registry  register tx ${registerTx.raw_len} bytes (intrinsic gas ${registerTx.intrinsic_gas}), ` +
    `signature-only tx ${omittedMs.toFixed(1)} ms (${omitted.raw_len} bytes, intrinsic gas ${omitted.intrinsic_gas}; full form ${full.raw_len} bytes, ${full.intrinsic_gas})`,
);

// A 2-of-3 account whose owners use three different schemes: a pair signs, all three are not minimal.
const owners = ['falcon512', 'slh-dsa-sha2-128s', 'p521'].map((scheme) => keys[scheme]);
const account = playground.call('config_derive', { salt: randomHex(32), threshold: 2, owners: owners.map((key) => [key.address, 1]) });
const configTx = (signers) => playground.call('config_tx', {
  account: account.address, config: account.config, keys: signers.map((key) => key.key),
  tx: { chain_id: 84538453, nonce: 0, max_fee_per_gas: 2000000000, max_priority_fee_per_gas: 1000000, calls: [{ to: recipient, value: '0x1' }] },
});
for (const pair of [[owners[0], owners[1]], [owners[1], owners[2]], [owners[0], owners[2]]]) {
  const [configured, configMs] = timed(() => configTx(pair));
  assert.equal(configured.raw.slice(0, 4), '0x79');
  assert.equal(configured.sender.toLowerCase(), account.address.toLowerCase());
  console.log(
    `2-of-3 ${pair.map((key) => key.scheme).join(' + ').padEnd(28)} tx ${configMs.toFixed(1)} ms ` +
      `(auth blob ${configured.sender_auth_len} bytes, intrinsic gas ${configured.intrinsic_gas})`,
  );
}
assert.throws(() => configTx(owners), /not minimal/);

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
