# Quantum exposure of Base L2 system addresses in the devnet

This audit lists every privileged or fund-routing address on the Base L2 devnet (Docker devnet, `etc/docker`). For each one it says whether an attacker who can compute a secp256k1 private key from a public key could take it over, and gives the smallest devnet change that fixes it using `docs/pq/SPEC.md`. All paths are relative to the `base/` repository at `15102f76f9`. I only read files; nothing was built or run.

## Answer

- **Broken (k1 key, public key exposed): 6 roles.** Counted as address slots that is 9, because the four fee-vault recipients count separately. They all come down to two Anvil keys plus the dev prefunds:
  - Anvil #5 is both the unsafe block signer and the activation-registry admin.
  - Anvil #0 is the L2 ProxyAdmin owner and all four fee-vault recipients.
  - Prefunded dev accounts.
  - Anvil #9 (and #3/#4 in HA mode), whose keys double as p2p node keys.

  Every devnet key also comes from the published Anvil mnemonic (`etc/docker/devnet-env:3-23`), so these roles are already broken classically. The quantum finding is about the role pattern, not about these particular keys.
- **Broken, low impact (keyless by synthetic signature): 2.** These are the EIP-4788 and EIP-2935 deployer accounts. An attacker gains nothing beyond funds sent to them.
- **Soon broken (k1, public key not yet exposed): 0.** No devnet k1 key is unexposed.
- **Already resistant:** the depositor and the upgrade deployer constants (keyless, about 2^80 Grover work), the deposit and system-transaction paths (protocol-enforced), and every predeploy and Base precompile. That is safe only so far as their controller is safe: the predeploys trace back to the ProxyAdmin owner, and the activation registry to its admin.

The three changes that matter most:

1. **Point the L2 owner at a PQ or configurable account.** `etc/docker/everest-contracts/deploy.go:85` passes `chain.Roles.L2ProxyAdminOwner` as `owner`. That one argument becomes the ProxyAdmin owner and all four vault recipients (`DevnetGenesis.s.sol:76-80`). Today it can upgrade every predeploy, including the bridges, the message passer and the vaults. Passing a PQ address there fixes 5 slots and touches no L1 state.
2. **Move the activation-registry admin off the sequencer key.** The admin is `DEVNET_BERYL_ACTIVATION_ADMIN_ADDRESS = 0x9965…A4dc`, which is Anvil #5 (`crates/common/chains/src/config.rs:168-173`, mapped at `:341`). Anvil #5 is the sequencer, and it signs every gossiped block (`crates/consensus/gossip/src/block_validity.rs:194`). Change the constant and set `L2_ACTIVATION_ADMIN_ADDR` for `setup-devnet` (`etc/docker/docker-compose.yml:33-63`).
3. **Make the sequencer a PQ unsafe block signer (C4).** Set `SEQUENCER_ADDR` (`devnet-env:28`) to the PQ address, and replace `--p2p.sequencer.key ${SEQUENCER_KEY}` (`docker-compose.yml:341-342`) with `--p2p.sequencer.pq-scheme/--p2p.sequencer.pq-seed` (SPEC:240-241).

**Corrections to the earlier recon inventory (not in this repository):**
- `FEE_RECIPIENT` (`docker-compose.yml:145,176`) belongs to the L1 Lighthouse services `l1-cl`/`l1-vc` (`:109`, `:161`), not to L2.
- `0xcb00…00` appears only in test modules (`crates/execution/chainspec/src/spec.rs:755` starts `mod tests`; the uses are at `:1146`, `:1203`, `:1287`).
- Withdrawal network `1` means LOCAL (L2), not L1 (`DevnetGenesis.s.sol:85`).

## How the devnet sets roles

- `setup-devnet` runs a forked `op-deployer` (`docker-compose.yml:65`) built from `github.com/base/optimism@896142b3` (`etc/docker/Dockerfile.devnet:31`).
- The fork's `baseIntent` reads `DEPLOYER_ADDR`, `SEQUENCER_ADDR` and the other role addresses from the environment (`etc/docker/everest-contracts/deploy_test.go:19-22`). Its source is not in this repository.
- The L2 owner mapping is inferred. `etc/systems/src/config/l2_intent.rs:31-48` maps the deployer to `l2ProxyAdminOwner` and the vault recipients, and the sequencer to `unsafeBlockSigner`. The Docker path is assumed to do the same.
- The L2 predeploy Solidity (FeeVault, ProxyAdmin, Proxy, L1Block, GasPriceOracle) comes from `base/contracts@b9b76d97` (`Dockerfile.devnet:46`) and is not in the repo. Access-control claims about those contracts are marked *inferred*.
- Preinstalls are written by `SetPreinstalls.s.sol` (`Dockerfile.devnet:54`). I used `crates/common/genesis-json/res/zeronet_base.json:819-15349` as the reference list; that the devnet gets the same set is *inferred*.

## Table A: k1 EOA, public key exposed (broken)

| Address or role | Where defined | Who controls funds or power | Exposure | Devnet fix |
|---|---|---|---|---|
| Unsafe block signer / sequencer `0x9965…A4dc` (Anvil #5) | `devnet-env:28-29`; `docker-compose.yml:341-342`; L1 slot via `deploy.go:60` → `DevnetGenesis.s.sol:23` | Sequencer key. Every node accepts only blocks that recover to this address (`block_validity.rs:194-201`); nodes read it from L1 storage (`crates/consensus/cli/src/p2p.rs:423-445`) and from L1 logs (`l1_watcher/actor.rs:403`) | Signs every unsafe block, so the public key is public | PQ signer (C4): `devnet-env:28` = PQ address, `docker-compose.yml:341-342` → PQ flags. This changes a value in L1 genesis, not L1 contract code (see question 1) |
| Activation-registry admin = same Anvil #5 | `crates/common/chains/src/config.rs:168-173,341`; read by `crates/common/precompiles/src/provider.rs:243-249` | Activates or deactivates B20 and policy features (`activation/storage.rs:94-100,136-175`); after Cobalt, can rotate the admin with `setAdmin` (`:104-131`); a non-zero stored admin wins (`:69-76`) | Exposed through the sequencer's block signatures | `config.rs:173` = PQ or configurable-account address, plus `L2_ACTIVATION_ADMIN_ADDR` in `docker-compose.yml:33-63`. Runtime alternative after Cobalt (block 22): the current admin calls `setAdmin(pq)` once |
| L2 ProxyAdmin owner, Anvil #0 `0xf39F…2266` (*inferred* to be the owner) | `DevnetGenesis.s.sol:76`; `deploy.go:85` | Upgrades every predeploy proxy. Proxies name `PROXY_ADMIN` as admin (`crates/common/evm/src/base_time.rs:117-119` for BaseTime; the others are *inferred*), so this means total control of L2 | Private key published (`devnet-env:5,27`) | `deploy.go:85`: pass a PQ or configurable owner in place of `chain.Roles.L2ProxyAdminOwner` (new env var, L2 only) |
| Sequencer, Base, L1 and Operator fee-vault recipients (4 slots) = owner | `DevnetGenesis.s.sol:77-80`, network LOCAL `:85-89` | All L2 fee revenue. `withdraw()` pays the recipient on L2 (*inferred* FeeVault behavior) | As above | Same one-line change at `deploy.go:85`. No L1 dependency, because withdrawals are LOCAL |
| Prefunded dev accounts | `DevnetGenesis.s.sol:91` (`fundDevAccounts`), `deploy.go:85` | Their own balances | Published Anvil keys | Out of role scope. Prefund PQ accounts as well (question 5) |
| Anvil #9 `0xa0Ee…9720`; Anvil #3/#4 in HA mode | `devnet-env:39-41` (`BUILDER_P2P_KEY` = Anvil #9 key, enode ID published); `:57-59,172-174`; used at `docker-compose.yml:297` | Funds held by those L2 accounts (that they are funded is *inferred*); the node identity keys | The enode ID *is* the secp256k1 public key, so it is exposed without any transaction | Use p2p keys not derived from funded accounts. Node identity itself is out of scope (SPEC:243) |

## Table B: keyless by synthetic signature

| Address or role | Where defined | Who controls funds or power | Exposure | Devnet fix |
|---|---|---|---|---|
| EIP-4788 deployer `0x0B79…C875` | `crates/consensus/upgrades/src/ecotone.rs:30,161` | Nobody | Its Nick's-method signature is public (*inferred* from EIP-4788; not in repo), so the key can be computed | None needed (see below) |
| EIP-2935 deployer `0x3462…D685` | `crates/consensus/upgrades/src/isthmus.rs:26,202` | Nobody | Same, from EIP-2935 (*inferred*) | None needed |

On L2 these addresses only appear as the `from` of upgrade deposits, which carry no signature (`crates/common/consensus/src/transaction/envelope.rs:594-595`). After deployment they hold nonce 1 (`zeronet_base.json:839-848`). An attacker with the computed key can:
- spend from nonce 1, deploying at a different CREATE address;
- take any ETH sent there;
- set an EIP-7702 delegation on the address.

They cannot redeploy the system contract: its address used nonce 0, and the target already has code and a nonzero nonce, so a CREATE there fails on collision. The same argument covers the Nick's-method deployer of `0x4e59…956C` (`zeronet_base.json:15209`). I found no trace of that deployer address (`0x3fab…5362`) in the repo.

## Table C: keyless by construction (about 2^80 Grover work)

Taking over a 160-bit address that was not derived from a known public key needs a secp256k1 key whose address equals it. That is a 2^160 search, about 2^80 with Grover (SPEC:253-256). PQ addresses (SPEC:36-40) and configurable accounts (SPEC:123) are in this class too.

| Address or role | Where defined | Who controls funds or power | Exposure | Devnet fix |
|---|---|---|---|---|
| L1 attributes depositor `0xDeaD…0001` | `crates/common/consensus/src/predeploys.rs:155` | Sends system deposits (L1 info, BaseTime, fork enables) | Constant | None |
| Upgrade deployers `0x4210…0000`–`…0007` | `predeploys.rs:164-191` | Senders of fork-time deploy deposits | Constant | None |
| `Address::ZERO` upgrade sender | `ecotone.rs:125,137`; `isthmus.rs:162-182`; `jovian.rs:96,116` | Calls predeploy proxies to switch implementations (that the proxy treats `address(0)` as admin is *inferred*) | Constant | None |

## Table D: contracts (follow to the controller)

| Address or role | Where defined | Who controls funds or power | Exposure | Devnet fix |
|---|---|---|---|---|
| Sequencer, Base, L1 and Operator fee vaults `0x4200…11/19/1a/1B` | `predeploys.rs:73,116,120,135` | Their recipient (Table A) | Broken through the owner | Table A |
| ProxyAdmin `0x4200…18` and all `0x4200…` predeploy proxies (bridges, messenger, `L2ToL1MessagePasser`, L1Block, GasPriceOracle, BaseTime) | `predeploys.rs:15-41,112` | ProxyAdmin owner (Table A); setters on L1Block and GasPriceOracle accept only the depositor (*inferred*) | Broken through the owner | Table A |
| Activation registry `0x8453…0001` | `crates/common/precompile-abi/src/lib.rs:10-11` | Activation admin | Broken through the admin | Table A |
| Policy registry `0x8453…0002`, B20 factory `0xB20F…` | `policy/storage.rs:81`; `b20_factory/storage.rs:20` | Gated by the activation registry. Per-policy and per-token admins are chosen by users, not the system (`policy/logic/v1.rs:80-88`; `b20_factory/logic/v1.rs:75-78`); built-in policies have a zero admin (`policy/logic/v1.rs:117`) | User-level | None (not system roles) |
| Nonce manager `0x8130…aa01`, tx context `0x8130…aa02` | `crates/common/base-tx/src/nonce.rs:26`; `tx_context/storage.rs:30` | No admin. I searched for `admin` and `owner` in `nonce/*.rs` and `tx_context/*.rs` and found nothing | None | None |
| Genesis preinstalls: create2deployer `0x13b0`, `0x4e59` proxy, Multicall3, Permit2, Safe singletons and factory, EntryPoint v0.6/v0.7, CreateX | `crates/common/evm/src/canyon.rs:7`; `zeronet_base.json:819-15349` (*inferred* to match the devnet) | Ownerless code, nonce 1. A deployer key cannot redeploy over them (CREATE collision) | None as addresses | None |

## Table E: protocol-enforced (no signature checked)

| Address or role | Where defined | Who controls funds or power | Exposure | Devnet fix |
|---|---|---|---|---|
| Deposit sender (`TxDeposit.from`) | `envelope.rs:594-595,620` returns `from` with no signature; deposits cannot enter the pool (`envelope.rs:349`) | Derivation only | None on L2 | None |
| User deposits, including aliasing | `crates/consensus/derive/src/attributes/stateful.rs:303-327` accepts only logs from the deposit contract; `from` is taken from the log topic (`crates/consensus/protocol/src/deposits.rs:53-67`) | The L1 portal. Aliasing happens on L1; no aliasing code exists in the node (I searched for `alias`) | An L1 EOA's L2 identity is as strong as its L1 key (out of scope) | None on L2 |
| L1 info, BaseTime and fork-enable deposits | `crates/common/consensus/src/info/variant.rs:234`; `crates/common/consensus/src/base_time.rs:257,288`; `ecotone.rs:149` | Derivation | None | None |
| Block coinbase | `stateful.rs:273` (`SEQUENCER_FEE_VAULT`) | Derivation forces fees into the vault | None | None |
| Base, L1 and operator fee routing | `crates/common/evm/src/base_tx.rs:1740-1743` | EVM handler | None | None |

## Out of scope (L1 and proofs; not analysed)

| Role | Where |
|---|---|
| Batcher (Anvil #6), shadow batcher (Anvil #9 on L1) | `devnet-env:30-31,128-129` |
| Proposer (#7), challenger (#8) | `devnet-env:32-35` |
| L1 SystemConfig owner, guardian, L1 ProxyAdmin owner | `DevnetGenesis.s.sol:22-23`; `deploy.go:60` |
| L1 Lighthouse fee recipient `FEE_RECIPIENT` | `docker-compose.yml:145,176` |
| L1 deposit senders, proof system | — |

## Other quantum-breakable dependencies on L2 (not addresses)

- **ecrecover `0x01` / k1 authenticator:** every legacy, 1559 and 7702 transaction, plus the bare Base-transaction paths (SPEC:30,68-70). In scope, but it stays enabled by design (SPEC:257-258).
- **Validity-predicate sidecar:** an EIP-712 signature "by the transaction sender" (`crates/execution/txpool/src/validity_authorization.rs:13-27`). k1-only, and PQ senders cannot use it. In scope; this is a gap for C2.
- **EIP-7702 delegations:** a forged authorization hands an exposed EOA to attacker code (`envelope.rs:590`). PQ 7702 is a non-goal (SPEC:47-48).
- **BN254 `0x08`, BLS12-381 `0x0c/0x0e/0x0f`** (`crates/common/evm2/src/precompiles.rs:16-19`): protect app-level proofs and signatures. Out of scope.
- **KZG point evaluation `0x0a`:** I did not find it in the Base precompile files; it is *inferred* to come from the upstream set. Out of scope.
- **P256VERIFY `0x100`** (`evm2/src/precompiles.rs:197`): passkey wallets. Out of scope.
- **Permit2, Safe and EntryPoint ecrecover:** user-level authorization. Out of scope.
- **Node identity keys and transport encryption:** devp2p `--p2p-secret-key-hex`, libp2p `--p2p.priv.path` (`docker-compose.yml:297,335`), ENR and Noise. Out of scope (SPEC:243-244).
- **Remote block signer** (`p2p.rs:323`): classical. Out of scope.

**Searched for and not found:**
- flashblocks or builder authorization keys (only `CompactFlashblockMetadata` in `crates/common/genesis/src/feature.rs:162-164`);
- the source of the fork's `baseIntent` and its `L2_ACTIVATION_ADMIN_ADDR` default;
- the deployers of `0x4e59`, Multicall3 and Safe;
- any onchain GovernanceToken or DeployerWhitelist owner. Their code is not in the repo; not checked.

## Risks of the fixes

- A PQ owner or admin can act only through Base transactions with a named sender (SPEC:47-48,68). That needs `PqTransactionAuth` (Zenith, block 100 in `zenith` mode, `etc/docker/Justfile:317-320`), so between Beryl (block 21) and Zenith nobody can activate features.
- `etc/systems/tests/activation_registry.rs:59` and `etc/systems/src/benchmark_cli.rs:713` hard-code Anvil #5 as the admin. They break if `config.rs:173` changes.
- PQ devnet seeds will sit in env files, so they stay classically public. They are quantum-resistant, not secret.

## Open questions for the owner

1. Is writing a PQ address into the L1 `SystemConfig.unsafeBlockSigner` genesis value acceptable as "config, not L1 contracts", as SPEC §7 assumes?
2. For the ProxyAdmin owner and the activation admin, should we use a single-key PQ address, or a 2-of-2 configurable account (C6, which is not built yet)?
3. Is it acceptable that PQ-owned roles cannot act before Zenith (block 100)?
4. Should the dev prefund also fund PQ accounts, or replace Anvil accounts with them?
5. Should the validity-predicate sidecar support PQ senders in C2, or stay k1-only?
