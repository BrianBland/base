// The playground page. Keys and signing live in the WebAssembly module; this file only drives the tabs and
// talks to the local server (/api/*). It never contacts any other host.
import { PlaygroundWasm, randomHex } from './playground-wasm.js';

const $ = (id) => document.getElementById(id);
const NONCE_SELECTOR = '0xaffed0e0'; // PqMultisigAccount.nonce()
const GET_CONFIG_HASH_SELECTOR = 'f96e6ce9'; // IConfigurableAccounts.getConfigHash(address)

const keys = [];
// The module's `schemes` list: every scheme the node supports, in its order.
let schemes = [];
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

const schemeInfo = (scheme) => schemes.find((info) => info.scheme === scheme);
const schemeLabel = (scheme) => schemeInfo(scheme).label;

const receiptStatus = (receipt) => (receipt.status === '0x1' ? 'success' : 'reverted');

// ---------- keys ----------

function refreshKeySelects() {
  for (const select of document.querySelectorAll('select[data-keys]')) {
    const filter = select.dataset.keys;
    const previous = select.value;
    select.replaceChildren();
    if (filter === 'any') select.append(new Option('pick a key…', ''));
    for (const key of keys) {
      const matches = {
        any: true,
        pq: key.scheme !== 'secp256k1',
        'solidity-pq': schemeInfo(key.scheme).solidity_pq_owner,
      }[filter] ?? key.scheme === filter;
      if (matches) select.append(new Option(`#${key.key} ${schemeLabel(key.scheme)} ${key.address}`, String(key.key)));
    }
    if ([...select.options].some((option) => option.value === previous)) select.value = previous;
  }
  $('balance-rows').replaceChildren(...keys.map((key) => row([`#${key.key}`, schemeLabel(key.scheme), key.address, key.balance ?? '?'])));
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

async function generateKey(scheme) {
  const label = schemeLabel(scheme);
  show('keys-out', `Generating a ${label} key…`);
  await nextFrame();
  try {
    const [info, keygenMs] = timed(() => wasm.call('key_from_seed', { scheme, seed: randomHex(32) }));
    show('keys-out', `Signing with the ${label} key…`);
    await nextFrame();
    const hash = randomHex(32);
    const [signed, signMs] = timed(() => wasm.call('sign', { key: info.key, hash }));
    const [verified, verifyMs] = timed(() => wasm.call('verify', { key: info.key, hash, signature: signed.signature }));
    if (!verified.valid) throw new Error('the fresh signature did not verify');
    addKey(info);
    $('key-rows').append(row([
      `#${info.key}`, label, info.address, `${info.public_key_len} B`, `${info.signature_len} B`,
      ms(keygenMs), ms(signMs), ms(verifyMs),
    ]));
    show('keys-out', `Public key ${info.public_key}`);
  } catch (error) {
    show('keys-out', `Error: ${error.message}`);
  }
}

// One button per scheme, id `gen-<scheme>`.
function addGenerateButtons() {
  for (const { scheme, label } of schemes) {
    const button = document.createElement('button');
    button.id = `gen-${scheme}`;
    button.textContent = `Generate ${label}`;
    button.addEventListener('click', async () => {
      button.disabled = true;
      await generateKey(scheme);
      button.disabled = false;
    });
    $('generate-buttons').append(button, ' ');
  }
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

// `omitKey` signs with the signature alone (a registered Falcon-512 key). A transaction the node refuses
// throws, with the node's message.
async function sendBase(key, calls, executionGas, omitKey = false) {
  const tx = { chain_id: chainId, nonce: await nonceOf(key.address), ...(await fees()), calls, execution_gas: executionGas };
  await nextFrame();
  const [built, signMs] = timed(() => wasm.call('base_tx', { key: key.key, tx, omit_key: omitKey }));
  await rpc('eth_sendRawTransaction', built.raw);
  const receipt = await waitForReceipt(built.hash);
  return { built, signMs, receipt, omitKey };
}

async function sendBaseTransfer(key, to, value, omitKey) {
  const call = { to, value: toHex(value) };
  return sendBase(key, [call], await newAccountGas(call), omitKey);
}

const authForm = (key, omitKey) => (key.scheme === 'secp256k1' ? 'secp256k1' : omitKey ? 'signature only' : 'full (key + signature)');

function recordSend(action, { key, built, receipt, omitKey }) {
  $('send-history-rows').append(row([
    action, `#${key.key} ${schemeLabel(key.scheme)}`, authForm(key, omitKey), `${built.raw_len} B`, `${built.sender_auth_len} B`,
    `${built.intrinsic_gas} (${built.sender_auth_gas})`, String(built.gas_limit), receiptStatus(receipt),
    String(BigInt(receipt.gasUsed)), built.hash,
  ]));
}

// Whether the selected named sender's key is registered: `true`, `false`, or `undefined` for a key the
// registry cannot hold. Shown in #send-registry-status, whose data-registered is `true`, `false` or `n/a`.
async function refreshRegistry() {
  const status = $('send-registry-status');
  const key = keys[Number($('send-pq').value)];
  if (!key || key.scheme !== 'falcon512') {
    status.dataset.registered = 'n/a';
    status.textContent = 'only a Falcon-512 key can be registered';
    return undefined;
  }
  const { lookup } = wasm.call('key_registration', { key: key.key });
  const output = await rpc('eth_call', lookup, 'latest');
  // `registeredKey` returns the authenticator in its first word, zero for an account with no entry.
  const registered = output.length > 2 && BigInt(output.slice(0, 66)) !== 0n;
  status.dataset.registered = String(registered);
  status.textContent = registered
    ? `#${key.key} is registered: sends carry the signature alone unless the full form is checked`
    : `#${key.key} is not registered`;
  return registered;
}

$('send-pq').addEventListener('change', () => refreshRegistry().catch((error) => append('send-out', `Error: ${error.message}`)));
onClick('send-registry-check', 'send-out', refreshRegistry);

onClick('send-register', 'send-out', async () => {
  const key = selectedKey('send-pq');
  if (key.scheme !== 'falcon512') throw new Error('only a Falcon-512 key can be registered');
  const { register, register_execution_gas: executionGas } = wasm.call('key_registration', { key: key.key });
  show('send-out', `Registering the key of #${key.key} from its own account…`);
  const result = await sendBase(key, [register], executionGas);
  recordSend('register', { key, ...result });
  append('send-out', `Registration ${result.built.hash}: ${receiptStatus(result.receipt)}, gas used ${BigInt(result.receipt.gasUsed)}.`);
  await refreshRegistry();
});

onClick('send-go', 'send-out', async () => {
  const pq = selectedKey('send-pq');
  const k1 = selectedKey('send-k1');
  const to = requireAddress($('send-to').value);
  const value = parseEther($('send-amount').value);
  const omitKey = (await refreshRegistry()) === true && !$('send-full-form').checked;
  show('send-out', 'Signing and sending both transactions…');
  const results = [];
  for (const [key, omit] of [[pq, omitKey], [k1, false]]) {
    const result = { key, ...(await sendBaseTransfer(key, to, value, omit)) };
    recordSend('transfer', result);
    results.push(result);
  }
  const line = (label, pick) => row([label, ...results.map(pick)]);
  $('send-rows').replaceChildren(
    line('Sender', (r) => `${r.built.sender} (${schemeLabel(r.key.scheme)})`),
    line('Auth form', (r) => authForm(r.key, r.omitKey)),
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
  show('pre-out', `Signing with ${schemeLabel(key.scheme)}…`);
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
  const { signature_len: signatureLen } = schemes.find((info) => info.precompile?.toLowerCase() === lastPrecompile.precompile.toLowerCase());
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
  show('ms-out', `Deploying with owners ${k1.address} (secp256k1) and ${pq.address} (${schemeLabel(pq.scheme)})…`);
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

// ---------- M-of-N ----------

// `draft` is the owner set being edited; `account` is the derived account with its current owners.
const mofn = { draft: [], account: undefined, busy: false };
const ROTATION_EXECUTION_GAS = 50_000;

function onMofnClick(id, handler) {
  onClick(id, 'mofn-out', async () => {
    if (mofn.busy) throw new Error('wait for the current M-of-N action');
    mofn.busy = true;
    try {
      await handler();
    } finally {
      mofn.busy = false;
    }
  });
}

const ownerPairs = (owners) => owners.map(({ key, weight }) => [key.address, weight]);
const totalWeight = (owners) => owners.reduce((sum, owner) => sum + owner.weight, 0);

function readThreshold() {
  const threshold = Number($('mofn-threshold').value);
  if (!Number.isInteger(threshold) || threshold < 1 || threshold > 255) throw new Error('threshold must be 1 to 255');
  return threshold;
}

function renderMofnDraft() {
  $('mofn-draft-rows').replaceChildren(...mofn.draft.map(({ key, weight }) => row([`#${key.key}`, schemeLabel(key.scheme), key.address, String(weight)])));
  $('mofn-draft-total').textContent = `${mofn.draft.length} owners, total weight ${totalWeight(mofn.draft)}`;
}

// Current owners, each with a signer checkbox `mofn-sign-<key handle>`.
function renderMofnAccount() {
  const { account } = mofn;
  $('mofn-account').textContent = account.address;
  $('mofn-config').textContent = `Threshold ${account.threshold} of total weight ${totalWeight(account.owners)}, configuration hash ${account.hash}.`;
  $('mofn-current-rows').replaceChildren(...account.owners.map(({ key, weight }) => {
    const checkbox = document.createElement('input');
    checkbox.type = 'checkbox';
    checkbox.id = `mofn-sign-${key.key}`;
    const cell = document.createElement('td');
    cell.append(checkbox);
    const tr = row([`#${key.key}`, schemeLabel(key.scheme), key.address, String(weight)]);
    tr.prepend(cell);
    return tr;
  }));
}

function currentMofnAccount() {
  if (!mofn.account) throw new Error('derive the account first');
  return mofn.account;
}

function checkedSigners(account) {
  const signers = account.owners.filter(({ key }) => $(`mofn-sign-${key.key}`).checked);
  if (signers.length === 0) throw new Error('check at least one owner to sign');
  return signers;
}

// Builds, signs and submits one transaction of the account, recording its size, gas and outcome. A
// non-minimal signer set is refused by the module before anything is signed; a set below the threshold is
// sent so the node's rejection is shown. Returns the receipt of an included transaction.
async function sendFromMofn(action, account, signers, call, executionGas) {
  const signerText = signers.map(({ key, weight }) => `#${key.key} ${schemeLabel(key.scheme)} (weight ${weight})`).join(' + ');
  const weightText = `${totalWeight(signers)} of ${account.threshold}`;
  const record = (built, signMs, result, gasUsed = '') => $('mofn-send-rows').append(row([
    action, signerText, weightText,
    built ? `${built.sender_auth_len} B` : '', built ? `${built.intrinsic_gas} (${built.sender_auth_gas})` : '',
    built ? String(built.gas_limit) : '', signMs === undefined ? '' : ms(signMs), result, gasUsed,
  ]));
  const tx = { chain_id: chainId, nonce: await nonceOf(account.address), ...(await fees()), calls: [call], execution_gas: executionGas };
  append('mofn-out', `${action}: signing with ${signerText}…`);
  await nextFrame();
  let built;
  let signMs;
  try {
    [built, signMs] = timed(() => wasm.call('config_tx', { account: account.address, config: account.config, keys: signers.map(({ key }) => key.key), tx }));
  } catch (error) {
    record(undefined, undefined, 'refused by the page');
    append('mofn-out', `${action}: refused, not sent: ${error.message}`);
    return undefined;
  }
  try {
    await rpc('eth_sendRawTransaction', built.raw);
  } catch (error) {
    record(built, signMs, 'rejected by the node');
    append('mofn-out', `${action}: rejected by the node: ${error.message}`);
    return undefined;
  }
  const receipt = await waitForReceipt(built.hash);
  record(built, signMs, receiptStatus(receipt), String(BigInt(receipt.gasUsed)));
  append('mofn-out', `${action}: included ${built.hash}, ${receiptStatus(receipt)}.`);
  return receipt.status === '0x1' ? receipt : undefined;
}

async function newAccountGas(call) {
  if (BigInt(call.value) === 0n) return 0;
  const [balance, nonce, code] = await Promise.all([
    rpc('eth_getBalance', call.to, 'latest'), nonceOf(call.to), rpc('eth_getCode', call.to, 'latest'),
  ]);
  return BigInt(balance) === 0n && nonce === 0 && code === '0x' ? wasm.call('new_account_gas') : 0;
}

onMofnClick('mofn-add-owner', async () => {
  const key = selectedKey('mofn-owner-key');
  const weight = Number($('mofn-owner-weight').value);
  if (!Number.isInteger(weight) || weight < 1 || weight > 255) throw new Error('weight must be 1 to 255');
  if (mofn.draft.some((owner) => owner.key.address === key.address)) throw new Error(`key #${key.key} is already an owner`);
  mofn.draft.push({ key, weight });
  renderMofnDraft();
});

onMofnClick('mofn-clear-owners', async () => {
  mofn.draft = [];
  renderMofnDraft();
});

onMofnClick('mofn-derive', async () => {
  const threshold = readThreshold();
  const derived = wasm.call('config_derive', { salt: randomHex(32), threshold, owners: ownerPairs(mofn.draft) });
  mofn.account = { ...derived, threshold, owners: [...mofn.draft] };
  renderMofnAccount();
  show('mofn-out', `Derived ${derived.address}, configuration hash ${derived.hash}. Fund it next.`);
});

onMofnClick('mofn-fund', async () => {
  const account = currentMofnAccount();
  const { tx_hash } = await api('/api/faucet', { address: account.address });
  const receipt = await waitForReceipt(tx_hash);
  if (receipt.status !== '0x1') throw new Error(`funding transaction ${tx_hash} reverted`);
  append('mofn-out', `Funded (${tx_hash}).`);
});

onMofnClick('mofn-send', async () => {
  const account = currentMofnAccount();
  const call = { to: requireAddress($('mofn-to').value), value: toHex(parseEther($('mofn-amount').value)), data: '0x' };
  await sendFromMofn('Transfer', account, checkedSigners(account), call, await newAccountGas(call));
});

onMofnClick('mofn-rotate', async () => {
  const account = currentMofnAccount();
  const threshold = readThreshold();
  const update = wasm.call('config_update', { account: account.address, config: account.config, threshold, owners: ownerPairs(mofn.draft) });
  const receipt = await sendFromMofn('updateConfig', account, checkedSigners(account), update.call, ROTATION_EXECUTION_GAS);
  if (!receipt) return;
  mofn.account = { ...account, config: update.config, hash: update.hash, threshold, owners: [...mofn.draft] };
  renderMofnAccount();
  append('mofn-out', `Rotated: the same account now has the owner set above, configuration hash ${update.hash}.`);
});

// ---------- recovery ----------

let recoveryKey;

onClick('rec-derive', 'rec-out', async () => {
  const index = Number($('rec-index').value);
  if (!Number.isInteger(index) || index < 0) throw new Error('index must be a non-negative integer');
  const derived = wasm.call('key_from_mnemonic', { mnemonic: $('rec-mnemonic').value, index });
  // A recovery retires the account's secp256k1 key, which would stop the faucet for everyone.
  if (faucetAddress && derived.address.toLowerCase() === faucetAddress.toLowerCase()) {
    throw new Error('this is the faucet\'s own account: recovering it would retire the faucet key. Use another index.');
  }
  recoveryKey = { ...derived, index };
  addKey(recoveryKey);
  $('rec-account').textContent = `m/44'/60'/0'/0/${index} → ${recoveryKey.address} (added as key #${recoveryKey.key})`;
});

// The proof commits to the whole transaction body, so the body is fixed first (nonce and fees
// included), shown to the user, proven, and then that same body is submitted with the proof.
let recoveryTx;
let faucetAddress;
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
  schemes = wasm.call('schemes');
  addGenerateButtons();
  $('pre-precompiles').textContent = schemes
    .filter((info) => info.precompile)
    .map((info) => `${info.precompile} ${info.label}`)
    .join(', ');
  const config = await api('/api/config');
  faucetAddress = config.faucet_address;
  chainId = config.chain_id;
  const randomRecipient = randomHex(20);
  $('send-to').value = randomRecipient;
  $('ms-to').value = randomRecipient;
  $('mofn-to').value = randomRecipient;
  show('config', [
    `Chain ${config.chain_id}.`,
    `PQ features ${config.pq_precompiles_active ? 'active' : 'NOT active (start the devnet with Zenith)'} on the latest block.`,
    config.faucet_address ? `Faucet ${config.faucet_address} sends ${formatEther(BigInt(config.faucet_amount_wei))} ETH.` : 'Faucet disabled.',
    `Recovery prover ${config.recovery_prover_configured ? 'configured' : 'not configured'}.`,
  ].join(' '));
  refreshKeySelects();
}

start().catch((error) => show('config', `Error: ${error.message}`));
