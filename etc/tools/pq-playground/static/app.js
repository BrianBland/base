// The playground page. Keys and signing live in the WebAssembly module; this file only drives the tabs and
// talks to the local server (/api/*). It never contacts any other host.
import { PlaygroundWasm, randomHex } from './playground-wasm.js';

const $ = (id) => document.getElementById(id);
const SCHEME_NAMES = { secp256k1: 'secp256k1', falcon512: 'Falcon-512', leansphincs: 'leanSPHINCS' };
const NONCE_SELECTOR = '0xaffed0e0'; // PqMultisigAccount.nonce()
const GET_CONFIG_HASH_SELECTOR = 'f96e6ce9'; // IConfigurableAccounts.getConfigHash(address)

const keys = [];
let wasm;
let chainId;
let multisigAccount;

// ---------- helpers ----------

async function api(path, body) {
  const response = await fetch(path, body === undefined ? {} : {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  const json = await response.json().catch(() => ({ error: `HTTP ${response.status}` }));
  if (!response.ok) throw new Error(json.error ?? `HTTP ${response.status}`);
  return json;
}

async function rpc(method, ...params) {
  const response = await api('/api/rpc', { jsonrpc: '2.0', id: 1, method, params });
  if (response.error) throw new Error(`${method}: ${response.error.message ?? JSON.stringify(response.error)}`);
  return response.result;
}

// Lets the browser paint a status line before a long synchronous WebAssembly call.
const nextFrame = () => new Promise((resolve) => requestAnimationFrame(() => setTimeout(resolve, 0)));

function timed(fn) {
  const start = performance.now();
  const result = fn();
  return [result, performance.now() - start];
}

const ms = (value) => `${value.toFixed(1)} ms`;
const hexBytes = (hex) => (hex.length - 2) / 2;

function parseEther(text) {
  const [whole, fraction = ''] = text.trim().split('.');
  if (!/^\d+$/.test(whole || '0') || !/^\d*$/.test(fraction) || fraction.length > 18) {
    throw new Error(`not an ETH amount: ${text}`);
  }
  return BigInt(whole || '0') * 10n ** 18n + BigInt(fraction.padEnd(18, '0'));
}

function formatEther(wei) {
  const whole = wei / 10n ** 18n;
  const fraction = (wei % 10n ** 18n).toString().padStart(18, '0').replace(/0+$/, '');
  return fraction ? `${whole}.${fraction}` : `${whole}`;
}

const toHex = (value) => `0x${BigInt(value).toString(16)}`;

function requireAddress(text) {
  const address = text.trim();
  if (!/^0x[0-9a-fA-F]{40}$/.test(address)) throw new Error(`not an address: ${text}`);
  return address;
}

function show(id, lines) {
  $(id).textContent = Array.isArray(lines) ? lines.join('\n') : lines;
}

function append(id, line) {
  $(id).textContent += ($(id).textContent ? '\n' : '') + line;
}

// Runs a button handler, reporting errors in the tab's output area.
function onClick(id, out, handler) {
  $(id).addEventListener('click', async () => {
    $(id).disabled = true;
    try {
      await handler();
    } catch (error) {
      append(out, `Error: ${error.message}`);
    } finally {
      $(id).disabled = false;
    }
  });
}

function selectedKey(id) {
  const index = $(id).value;
  if (index === '') throw new Error('generate a key of the right scheme first (Keys tab)');
  return keys[Number(index)];
}

async function fees() {
  const [gasPrice, tip] = await Promise.all([rpc('eth_gasPrice'), rpc('eth_maxPriorityFeePerGas')]);
  return { max_fee_per_gas: Number(BigInt(gasPrice) * 2n + BigInt(tip)), max_priority_fee_per_gas: Number(BigInt(tip)) };
}

async function nonceOf(address) {
  return Number(BigInt(await rpc('eth_getTransactionCount', address, 'pending')));
}

async function waitForReceipt(hash) {
  for (let attempt = 0; attempt < 120; attempt += 1) {
    const receipt = await rpc('eth_getTransactionReceipt', hash);
    if (receipt) return receipt;
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  throw new Error(`no receipt for ${hash} after 60 s`);
}

const receiptStatus = (receipt) => (receipt.status === '0x1' ? 'success' : 'reverted');

// ---------- keys ----------

function refreshKeySelects() {
  for (const select of document.querySelectorAll('select[data-keys]')) {
    const filter = select.dataset.keys;
    const previous = select.value;
    select.replaceChildren();
    if (filter === 'any') select.append(new Option('pick a key…', ''));
    for (const key of keys) {
      const matches = filter === 'any' || (filter === 'pq' ? key.scheme !== 'secp256k1' : key.scheme === filter);
      if (matches) select.append(new Option(`#${key.key} ${SCHEME_NAMES[key.scheme]} ${key.address}`, String(key.key)));
    }
    if ([...select.options].some((option) => option.value === previous)) select.value = previous;
  }
  $('balance-rows').replaceChildren(...keys.map((key) => row([`#${key.key}`, SCHEME_NAMES[key.scheme], key.address, key.balance ?? '?'])));
}

function row(cells) {
  const tr = document.createElement('tr');
  for (const cell of cells) {
    const td = document.createElement('td');
    td.textContent = cell;
    tr.append(td);
  }
  return tr;
}

function addKey(info) {
  keys[info.key] = info;
  refreshKeySelects();
}

for (const button of document.querySelectorAll('[data-generate]')) {
  button.addEventListener('click', async () => {
    const scheme = button.dataset.generate;
    show('keys-out', `Generating a ${SCHEME_NAMES[scheme]} key…`);
    await nextFrame();
    try {
      const [info, keygenMs] = timed(() => wasm.call('key_from_seed', { scheme, seed: randomHex(32) }));
      const hash = randomHex(32);
      const [signed, signMs] = timed(() => wasm.call('sign', { key: info.key, hash }));
      const [verified, verifyMs] = timed(() => wasm.call('verify', { key: info.key, hash, signature: signed.signature }));
      if (!verified.valid) throw new Error('the fresh signature did not verify');
      addKey(info);
      $('key-rows').append(row([
        `#${info.key}`, SCHEME_NAMES[scheme], info.address, `${info.public_key_len} B`, `${info.signature_len} B`,
        ms(keygenMs), ms(signMs), ms(verifyMs),
      ]));
      show('keys-out', `Public key ${info.public_key}`);
    } catch (error) {
      show('keys-out', `Error: ${error.message}`);
    }
  });
}

// ---------- faucet ----------

$('faucet-key').addEventListener('change', () => {
  const key = keys[Number($('faucet-key').value)];
  if (key) $('faucet-address').value = key.address;
});

async function refreshBalances() {
  for (const key of keys) key.balance = formatEther(BigInt(await rpc('eth_getBalance', key.address, 'latest')));
  refreshKeySelects();
}

onClick('faucet-send', 'faucet-out', async () => {
  const address = requireAddress($('faucet-address').value);
  const { tx_hash } = await api('/api/faucet', { address });
  show('faucet-out', `Sent, transaction ${tx_hash}. Waiting for inclusion…`);
  const receipt = await waitForReceipt(tx_hash);
  append('faucet-out', `Included in block ${BigInt(receipt.blockNumber)}: ${receiptStatus(receipt)}.`);
  await refreshBalances();
});

onClick('faucet-refresh', 'faucet-out', refreshBalances);

// ---------- send ----------

async function sendBaseTransfer(key, to, value) {
  const tx = { chain_id: chainId, nonce: await nonceOf(key.address), ...(await fees()), calls: [{ to, value: toHex(value) }] };
  await nextFrame();
  const [built, signMs] = timed(() => wasm.call('base_tx', { key: key.key, tx }));
  await rpc('eth_sendRawTransaction', built.raw);
  const receipt = await waitForReceipt(built.hash);
  return { built, signMs, receipt };
}

onClick('send-go', 'send-out', async () => {
  const pq = selectedKey('send-pq');
  const k1 = selectedKey('send-k1');
  const to = requireAddress($('send-to').value);
  const value = parseEther($('send-amount').value);
  show('send-out', 'Signing and sending both transactions…');
  const results = [];
  for (const key of [pq, k1]) results.push({ key, ...(await sendBaseTransfer(key, to, value)) });
  const line = (label, pick) => row([label, ...results.map(pick)]);
  $('send-rows').replaceChildren(
    line('Sender', (r) => `${r.built.sender} (${SCHEME_NAMES[r.key.scheme]})`),
    line('Raw transaction', (r) => `${r.built.raw_len} B`),
    line('sender_auth', (r) => `${r.built.sender_auth_len} B`),
    line('Intrinsic gas', (r) => `${r.built.intrinsic_gas} (auth ${r.built.sender_auth_gas}, payload ${r.built.payload_gas})`),
    line('Gas limit', (r) => String(r.built.gas_limit)),
    line('Signing time', (r) => ms(r.signMs)),
    line('Hash', (r) => r.built.hash),
    line('Receipt', (r) => receiptStatus(r.receipt)),
    line('Gas used', (r) => String(BigInt(r.receipt.gasUsed))),
  );
  append('send-out', 'Done.');
});

// ---------- precompiles ----------

let lastPrecompile;

async function callPrecompile(precompile, input) {
  const call = { to: precompile, data: input };
  const [output, gas] = await Promise.all([
    rpc('eth_call', call, 'latest'),
    rpc('eth_estimateGas', call, 'latest').catch((error) => `failed: ${error.message}`),
  ]);
  const verdict = output === `0x${'0'.repeat(63)}1` ? 'valid (returned 1)' : `invalid (returned ${output === '0x' ? 'empty output' : output})`;
  return [`Precompile ${precompile}, input ${hexBytes(input)} B`, `Result: ${verdict}`, `eth_estimateGas: ${typeof gas === 'string' && gas.startsWith('0x') ? BigInt(gas) : gas}`];
}

onClick('pre-sign', 'pre-out', async () => {
  const key = selectedKey('pre-key');
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode($('pre-message').value)));
  const hash = `0x${Array.from(digest, (byte) => byte.toString(16).padStart(2, '0')).join('')}`;
  show('pre-out', 'Signing…');
  await nextFrame();
  const [input, signMs] = timed(() => wasm.call('precompile_input', { key: key.key, hash }));
  lastPrecompile = input;
  show('pre-out', [`Message hash ${hash}`, `Signed in ${ms(signMs)}`, ...(await callPrecompile(input.precompile, input.input))]);
});

onClick('pre-corrupt', 'pre-out', async () => {
  if (!lastPrecompile) throw new Error('sign a message first');
  const index = Number($('pre-index').value);
  if (!Number.isInteger(index) || index < 0 || index >= lastPrecompile.input_len) {
    throw new Error(`byte index must be 0 to ${lastPrecompile.input_len - 1}`);
  }
  const at = 2 + index * 2;
  const byte = parseInt(lastPrecompile.input.slice(at, at + 2), 16) ^ 0x01;
  const corrupted = lastPrecompile.input.slice(0, at) + byte.toString(16).padStart(2, '0') + lastPrecompile.input.slice(at + 2);
  const signatureLen = lastPrecompile.precompile.endsWith('0201') ? 666 : 7740;
  const part = index < 32 ? 'message' : index < lastPrecompile.input_len - signatureLen ? 'public key' : 'signature';
  show('pre-out', [`Flipped the low bit of byte ${index} (${part})`, ...(await callPrecompile(lastPrecompile.precompile, corrupted))]);
});

// ---------- 2-of-2 ----------

async function sendEip1559(key, to, data, value = 0n) {
  const tx = { chain_id: chainId, nonce: await nonceOf(key.address), ...(await fees()), to, value: toHex(value), data };
  const estimate = BigInt(await rpc('eth_estimateGas', { from: key.address, to: to ?? undefined, data, value: tx.value }));
  tx.gas_limit = Number((estimate * 12n) / 10n);
  const built = wasm.call('eip1559_tx', { key: key.key, tx });
  await rpc('eth_sendRawTransaction', built.raw);
  return { built, receipt: await waitForReceipt(built.hash) };
}

onClick('ms-deploy', 'ms-out', async () => {
  const k1 = selectedKey('ms-k1');
  const pq = selectedKey('ms-pq');
  const { init_code } = wasm.call('multisig_init_code', { k1_owner: k1.address, pq_key: pq.key });
  show('ms-out', `Deploying with owners ${k1.address} (secp256k1) and ${pq.address} (${SCHEME_NAMES[pq.scheme]})…`);
  const { built, receipt } = await sendEip1559(k1, null, init_code);
  if (receipt.status !== '0x1') throw new Error(`deployment reverted (${built.hash})`);
  multisigAccount = { address: built.created, k1: k1.key, pq: pq.key };
  $('ms-account').textContent = built.created;
  append('ms-out', `Deployed at ${built.created}, gas used ${BigInt(receipt.gasUsed)}.`);
});

onClick('ms-fund', 'ms-out', async () => {
  if (!multisigAccount) throw new Error('deploy the account first');
  const { tx_hash } = await api('/api/faucet', { address: multisigAccount.address });
  const receipt = await waitForReceipt(tx_hash);
  const balance = formatEther(BigInt(await rpc('eth_getBalance', multisigAccount.address, 'latest')));
  append('ms-out', `Funded (${receiptStatus(receipt)}); account balance ${balance} ETH.`);
});

onClick('ms-execute', 'ms-out', async () => {
  if (!multisigAccount) throw new Error('deploy the account first');
  const relayer = keys[multisigAccount.k1];
  const call = { to: requireAddress($('ms-to').value), value: toHex(parseEther($('ms-amount').value)), data: '0x' };
  const nonce = await rpc('eth_call', { to: multisigAccount.address, data: NONCE_SELECTOR }, 'latest');
  const execution = (signers) => wasm.call('multisig_execute', {
    chain_id: chainId, account: multisigAccount.address, nonce, call, k1_key: multisigAccount.k1, pq_key: multisigAccount.pq, signers,
  });
  await nextFrame();
  for (const signers of ['k1', 'pq']) {
    const { calldata } = execution(signers);
    const label = signers === 'k1' ? 'secp256k1 signature alone' : 'PQ signature alone';
    try {
      await rpc('eth_call', { from: relayer.address, to: multisigAccount.address, data: calldata }, 'latest');
      append('ms-out', `${label}: accepted (unexpected!)`);
    } catch (error) {
      append('ms-out', `${label}: rejected (${error.message})`);
    }
  }
  const [both, signMs] = timed(() => execution('both'));
  append('ms-out', `Digest ${both.digest}, both owners signed in ${ms(signMs)}, calldata ${hexBytes(both.calldata)} B. Sending…`);
  const { built, receipt } = await sendEip1559(relayer, multisigAccount.address, both.calldata);
  append('ms-out', `Both signatures: ${receiptStatus(receipt)}, gas used ${BigInt(receipt.gasUsed)}, transaction ${built.hash}.`);
});

let nativeAccount;
let nativeBusy = false;

function onNativeClick(id, handler) {
  onClick(id, 'native-out', async () => {
    if (nativeBusy) throw new Error('wait for the current native account action');
    nativeBusy = true;
    try {
      await handler();
    } finally {
      nativeBusy = false;
    }
  });
}

function currentNativeAccount() {
  if (!nativeAccount) throw new Error('derive the native account first');
  return nativeAccount;
}

async function buildNativeTx(account, handles, call, executionGas = 0) {
  const tx = { chain_id: chainId, nonce: await nonceOf(account.address), ...(await fees()), calls: [call], execution_gas: executionGas };
  await nextFrame();
  return wasm.call('config_tx', { account: account.address, config: account.config, keys: handles, tx });
}

async function submitNativeTx(built) {
  const hash = await rpc('eth_sendRawTransaction', built.raw);
  const receipt = await waitForReceipt(hash);
  if (receipt.status !== '0x1') throw new Error(`transaction ${hash} reverted`);
  append('native-out', `Included ${hash}, ${BigInt(receipt.gasUsed)} gas, ${built.sender_auth_len} auth bytes.`);
}

onNativeClick('native-create', async () => {
  const k1 = selectedKey('ms-k1');
  const pq = selectedKey('ms-pq');
  const account = wasm.call('config_derive', { salt: randomHex(32), threshold: 2, owners: [[k1.address, 1], [pq.address, 1]] });
  nativeAccount = { ...account, k1, pq };
  show('native-account', account.address);
  show('native-out', `Derived configuration hash ${account.hash}.`);
});

onNativeClick('native-fund', async () => {
  const account = currentNativeAccount();
  const { tx_hash } = await api('/api/faucet', { address: account.address });
  const receipt = await waitForReceipt(tx_hash);
  if (receipt.status !== '0x1') throw new Error(`funding transaction ${tx_hash} reverted`);
  append('native-out', `Funded (${tx_hash}).`);
});

onNativeClick('native-send', async () => {
  const account = currentNativeAccount();
  const call = { to: requireAddress($('ms-to').value), value: toHex(parseEther($('ms-amount').value)) };
  let gas = 0;
  if (BigInt(call.value) > 0n) {
    const [balance, nonce, code] = await Promise.all([
      rpc('eth_getBalance', call.to, 'latest'), nonceOf(call.to), rpc('eth_getCode', call.to, 'latest'),
    ]);
    if (BigInt(balance) === 0n && nonce === 0 && code === '0x') gas = account.new_account_gas;
  }
  await submitNativeTx(await buildNativeTx(account, [account.k1.key, account.pq.key], call, gas));
  const partial = await buildNativeTx(account, [account.k1.key], call);
  try {
    await rpc('eth_sendRawTransaction', partial.raw);
  } catch (error) {
    if (!error.message.includes('signer weights do not reach the threshold')) throw error;
    append('native-out', `One signature rejected: ${error.message}`);
    return;
  }
  throw new Error('one signature was unexpectedly accepted');
});

onNativeClick('native-rotate', async () => {
  const account = currentNativeAccount();
  const pq = selectedKey('native-owner');
  if (pq.address === account.pq.address) throw new Error('select a different PQ owner');
  const update = wasm.call('config_update', {
    account: account.address, config: account.config, threshold: 2, owners: [[account.k1.address, 1], [pq.address, 1]],
  });
  await submitNativeTx(await buildNativeTx(account, [account.k1.key, account.pq.key], update.call, 50_000));
  nativeAccount = { ...account, pq, config: update.config, hash: update.hash };
  append('native-out', `Rotated to PQ owner ${pq.address}, configuration hash ${update.hash}.`);
});

// ---------- recovery ----------

let recoveryKey;

onClick('rec-derive', 'rec-out', async () => {
  const index = Number($('rec-index').value);
  if (!Number.isInteger(index) || index < 0) throw new Error('index must be a non-negative integer');
  recoveryKey = { ...wasm.call('key_from_mnemonic', { mnemonic: $('rec-mnemonic').value, index }), index };
  addKey(recoveryKey);
  $('rec-account').textContent = `m/44'/60'/0'/0/${index} → ${recoveryKey.address} (added as key #${recoveryKey.key})`;
});

// The proof commits to the whole transaction body, so the body is fixed first (nonce and fees
// included), shown to the user, proven, and then that same body is submitted with the proof.
let recoveryTx;
let recoveryProof;

function describeRecovery(built, owner) {
  const body = built.body;
  return [
    'The proof will authorize exactly this transaction:',
    `  chain ${body.chain_id}, sender ${body.sender}, nonce ${body.nonce}`,
    `  max fee ${body.max_fee_per_gas} wei/gas, priority fee ${body.max_priority_fee_per_gas} wei/gas, gas limit ${body.gas_limit}`,
    `  ${body.calls} calls, payer ${body.payer ?? 'the account itself'}`,
    `  new owner: 1-of-1 ${owner}, configuration hash ${built.config_hash}`,
    `  sender signature hash ${built.sender_signature_hash}`,
    `  committed new_owner ${built.new_owner}`,
    'A different nonce or fee is a different transaction and needs a new proof: fix the transaction again, then prove again.',
  ];
}

onClick('rec-fix', 'rec-out', async () => {
  if (!recoveryKey) throw new Error('derive the account first');
  const owner = selectedKey('rec-owner');
  const request = {
    chain_id: chainId, account: recoveryKey.address, owner: owner.address,
    nonce: await nonceOf(recoveryKey.address), ...(await fees()),
  };
  const built = wasm.call('recovery_tx', { tx: request });
  recoveryTx = { request, built, owner: $('rec-owner').value };
  recoveryProof = undefined;
  show('rec-out', describeRecovery(built, owner.address));
});

onClick('rec-prove', 'rec-out', async () => {
  if (!recoveryTx) throw new Error('fix the transaction first');
  if ($('rec-owner').value !== recoveryTx.owner) throw new Error('the owner changed; fix the transaction again');
  const { built } = recoveryTx;
  const lines = describeRecovery(built, recoveryTx.request.owner);
  const started = performance.now();
  show('rec-out', [...lines, 'Proving… 0 s']);
  const timer = setInterval(() => show('rec-out', [...lines, `Proving… ${Math.round((performance.now() - started) / 1000)} s`]), 1000);
  try {
    const proof = await api('/api/recovery/prove', {
      mnemonic: $('rec-mnemonic').value, index: recoveryKey.index, chain_id: chainId, account: recoveryKey.address,
      new_owner: built.new_owner,
    });
    recoveryProof = { proof: proof.proof, tx: recoveryTx };
    show('rec-out', [...lines, `Proof: ${proof.proof_len} B in ${proof.elapsed_ms} ms. Submit it next.`]);
  } finally {
    clearInterval(timer);
  }
});

onClick('rec-submit', 'rec-out', async () => {
  if (!recoveryProof || recoveryProof.tx !== recoveryTx) throw new Error('prove ownership of the fixed transaction first');
  const { request, built: fixed } = recoveryTx;
  const nonce = await nonceOf(recoveryKey.address);
  if (nonce !== request.nonce) {
    throw new Error(`the account's nonce is now ${nonce}, not ${request.nonce}; fix the transaction and prove again`);
  }
  const built = wasm.call('recovery_tx', { tx: { ...request, proof: recoveryProof.proof } });
  if (built.sender_signature_hash !== fixed.sender_signature_hash) throw new Error('the transaction differs from the proven one');
  append('rec-out', `Recovery transaction ${built.hash}: ${built.raw_len} B, gas limit ${built.body.gas_limit}. Sending…`);
  await rpc('eth_sendRawTransaction', built.raw);
  const receipt = await waitForReceipt(built.hash);
  const stored = await rpc('eth_call', { to: '0x813000000000000000000000000000000000aa03', data: `0x${GET_CONFIG_HASH_SELECTOR}${recoveryKey.address.slice(2).toLowerCase().padStart(64, '0')}` }, 'latest');
  append('rec-out', `Included in block ${BigInt(receipt.blockNumber)}: ${receiptStatus(receipt)}, gas used ${BigInt(receipt.gasUsed)}. getConfigHash = ${stored}.`);
});

// ---------- start ----------

for (const button of document.querySelectorAll('#tabs button')) {
  button.addEventListener('click', () => {
    for (const other of document.querySelectorAll('#tabs button, .tab')) other.classList.remove('active');
    button.classList.add('active');
    $(button.dataset.tab).classList.add('active');
  });
}

async function start() {
  const response = await fetch('pq_playground.wasm');
  if (!response.ok) throw new Error('pq_playground.wasm is missing; run etc/tools/pq-playground/build.sh');
  wasm = await PlaygroundWasm.fromBytes(await response.arrayBuffer());
  const config = await api('/api/config');
  chainId = config.chain_id;
  const randomRecipient = randomHex(20);
  $('send-to').value = randomRecipient;
  $('ms-to').value = randomRecipient;
  show('config', [
    `Chain ${config.chain_id}.`,
    `PQ features ${config.pq_precompiles_active ? 'active' : 'NOT active (start the devnet with Zenith)'} on the latest block.`,
    config.faucet_address ? `Faucet ${config.faucet_address} sends ${formatEther(BigInt(config.faucet_amount_wei))} ETH.` : 'Faucet disabled.',
    `Recovery prover ${config.recovery_prover_configured ? 'configured' : 'not configured'}.`,
  ].join(' '));
  refreshKeySelects();
}

start().catch((error) => show('config', `Error: ${error.message}`));
