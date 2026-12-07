# End-to-end run on the devnet: Falcon-512 sequencer and post-quantum system addresses

Docker devnet on the devbox (AMD Ryzen AI Max+ 395), `zenith` mode, single sequencer signing unsafe blocks with a
**Falcon-512** key on the `v5` gossip envelope (`L2_PQ_SEQUENCER_SCHEME=falcon512`) and
`L2_PQ_SYSTEM_ADDRESSES=1`. Release images built from `08d114b03b`; compose files and scripts from `639beac9dd`;
`base-pq` from `11a0db1638`. All 42 runner steps passed.

## System addresses

After start, the handoff script moved the L2 ProxyAdmin ownership and the four fee-vault recipients to the
leanSPHINCS address `0xfffea066936f5969ab50f19cdab213dd86a3f1be` and the activation-registry admin to the
leanSPHINCS address `0x833fd46b7083714823de8be2c200674506ebfe89`; the check script reported all ten rows as
matching. Then, on the running devnet:

- the former secp256k1 owner calling `SequencerFeeVault.setRecipient` reverted with
  `FeeVault_OnlyProxyAdminOwner`;
- the leanSPHINCS owner made the same call with a Base transaction and it succeeded (block 725, 348,084 gas,
  7,911 bytes, transaction `0x78f178a5d89308b77b5e0294506126583516bf861f7aead8b08779139a2f289e`).

## Block propagation

The builder logged `Published unsafe payload` every 200 ms and the follower logged the same block as an
external unsafe payload about 2 to 3 ms later. Builder, follower and RPC node stayed at the same height.
Before block 100, when PQ block signing activates, a PQ sequencer publishes nothing and followers advance
only through L1 derivation; that window was about one minute here.

## Runner steps

| Step | Status | Hash | Block | Block hash | Gas used | Raw bytes | Sender auth bytes | Payer auth bytes | Details |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Wait for PQ activation | passed | — | — | — | — | — | — | — | {"method":"eth_call","output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000201"} |
| Fund Falcon-512 | passed | 0x00cb98cc92b468623e990b1accfcd58dca6201ae168be3158587baec78f79452 | 595 | 0xed804f48f1731364692a59ee3f93840fba8e0e02d55abd128c6ea4142a5256b3 | 25200 | 120 | — | — | {"funded_address":"0xd294611eb51f7e5b58d1cc5081ae5a15ba0260cc","funded_wei":"0x16345785d8a0000"} |
| Fund leanSPHINCS | passed | 0x51bae5e749efd8b222f3e4c158ddd4601d2e41e83ac8ed7a5ff56610fcd780f7 | 598 | 0xcc1b78acf1660bcc9ddca5c03e20a9c84d7f5acec6a03250031ac334ca594319 | 25200 | 120 | — | — | {"funded_address":"0x895308637d07be0266ebd731300ce1b12bc7e3ca","funded_wei":"0x16345785d8a0000"} |
| Fund secp256k1 | passed | 0xc06588e7e06dfa8de26c8969731435a767ae608617c8aaae856496f088d63207 | 600 | 0x02274be31b05a6962aa415a0b94b90239898b09d68ebbf4910c50a5d1979c1c0 | 25200 | 120 | — | — | {"funded_address":"0xd9396deca7f0d3bd3d2a3ad70871638e7782d5a3","funded_wei":"0x16345785d8a0000"} |
| EIP-1559 baseline | passed | 0x3094bd3572d72a4b0c15041a8e68651292e473950ddbd760a8896122adf99739 | 603 | 0xc00a25a9e2b5ae75ef8b71b9bf4fad7d132825c7c6161e4395969dd440005130 | 25200 | 112 | — | — | {"sender":"0xd9396deca7f0d3bd3d2a3ad70871638e7782d5a3"} |
| Bare secp256k1 Base baseline | passed | 0xe4eb9813f6d1e5eb45e393f9c08362f4d5532e0ebdb92eb7aae6606cff4d7f47 | 605 | 0x5fdb3c220c03b0a48ca91905bbf5cadc1df6a5f5a6134d768a6ab90e2c59b53c | 26820 | 122 | 65 | 0 | {"payer":null,"sender":"0xd9396deca7f0d3bd3d2a3ad70871638e7782d5a3"} |
| Falcon-512 transfer | passed | 0x91c357e69d8a9bb83f913e6b70540b771f5d1325c963bbe909b297aa848bc7d5 | 608 | 0xdb33bcd25b2e65ae884a9e25dce71015e8b865c812316fbbba63e918d5e4dd7b | 52148 | 1662 | 1583 | 0 | {"payer":null,"sender":"0xd294611eb51f7e5b58d1cc5081ae5a15ba0260cc"} |
| leanSPHINCS transfer | passed | 0x0e5ec87874d50289c595ae7fc61ad0e7a072edf95cca91900a68ee8545b13575 | 611 | 0xe7f433e685021bfd4404fb5fa6f099f6293755776a55ae8a50571f2416bc61cc | 154492 | 7872 | 7792 | 0 | {"payer":null,"sender":"0x895308637d07be0266ebd731300ce1b12bc7e3ca"} |
| Falcon-512 named payer | passed | 0xd1236f1ae67bb48e7feb8c833910e05dcbcddc9123931024b42afb833de20cc8 | 613 | 0x720c56e6feee854d40079b70f4935c5095bd628692aacebda17f8c1767d18814 | 59848 | 1728 | 65 | 1583 | {"payer":"0xd294611eb51f7e5b58d1cc5081ae5a15ba0260cc","sender":"0xd9396deca7f0d3bd3d2a3ad70871638e7782d5a3"} |
| leanSPHINCS named payer | passed | 0x1a88feab2dd017fc0a47b589a8dd41f33b0107ffc9357c8d1559af3cac9175b4 | 617 | 0x7424f40cb8ea80a2040e5670f535e9d107114236ab7e8c7e5ed6de32715ec1e7 | 162192 | 7937 | 65 | 7792 | {"payer":"0x895308637d07be0266ebd731300ce1b12bc7e3ca","sender":"0xd9396deca7f0d3bd3d2a3ad70871638e7782d5a3"} |
| Falcon-512 corrupted signature rejected | passed | 0xd3e84f95189c31a57b8f4f93f032d5e01aecc5a2c1e54343f224645b080e43d7 | — | — | — | 1662 | 1583 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| leanSPHINCS corrupted signature rejected | passed | 0xcb0eedd0d4f3657264472763ad22766b99d8960737231ebaab7ed3806a8e8771 | — | — | — | 7872 | 7792 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| Falcon-512 verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":84183,"input_bytes":1595,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000201"} |
| Falcon-512 verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":84183,"input_bytes":1595,"output":"0x","precompile":"0x0000000000000000000000000000000000000201"} |
| leanSPHINCS verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":334764,"input_bytes":7804,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000202"} |
| leanSPHINCS verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":334764,"input_bytes":7804,"output":"0x","precompile":"0x0000000000000000000000000000000000000202"} |
| Solidity deploy Falcon-512 | passed | 0x4669cc13e748b3cce42133a5120a4afbe60a978af78ca45750d441af5bed0b70 | 620 | 0xdd0f655d62ca22020001e6612d2b3fa5d7597aec1b0f3dbe8121573f0fc0a0d1 | 946088 | 4249 | — | — | {"contract":"0xbb9d2ab401ab1efd62ce5507126b797170dce900"} |
| Solidity fund Falcon-512 | passed | 0x0df22d307a3bb5c4f4af808622bf6da2fda8f4b5d041809669f29c332865167d | 623 | 0xce1901875611280aae5938d1523126c2247082d2c8d7177a71a5d440636286ac | 25464 | 120 | — | — | {"funded_address":"0xbb9d2ab401ab1efd62ce5507126b797170dce900","funded_wei":"0x16345785d8a0000"} |
| Solidity execute Falcon-512 | passed | 0xc81ed257b688dac24347ecb8547eb7ddc4b3547c9c0eb388793e779eb4e45cc6 | 626 | 0xa894d8cb9cfdd55ae2694847882d335f031c5381347cdc444056050b6ba462ab | 116155 | 2136 | — | — | {"contract":"0xbb9d2ab401ab1efd62ce5507126b797170dce900"} |
| Solidity corrupted PQ signature reverts (Falcon-512) | passed | — | — | — | — | — | — | — | {"rpc_error":"eth_call: server returned an error response: error code 3: execution reverted, data: \"0xfedfa823\""} |
| Solidity deploy leanSPHINCS | passed | 0xf40cd8c7b691e0c2bfc8be7500fcf5fb43d446e8d23619f70b93f2f389cb6c54 | 628 | 0xc5c2ca1ab7222983f67dc7db9af558f690a19cd5505246cdb9d65b9fb3f799f5 | 946119 | 4249 | — | — | {"contract":"0xc1a7ce18199b460a8debd53a23dc2668d0c51027"} |
| Solidity fund leanSPHINCS | passed | 0x25df21e736f5bd03d152e51af78f71f6eb113c16d943cbbec131e1d076bdee41 | 631 | 0xdb4cc50384385fddcd4d61ada60550eeda872b754b87060a55f25a58b5a2c0ed | 25464 | 120 | — | — | {"funded_address":"0xc1a7ce18199b460a8debd53a23dc2668d0c51027","funded_wei":"0x16345785d8a0000"} |
| Solidity execute leanSPHINCS | passed | 0x0f58aaeec73a8a4861b779f3e851238f87f349cf73c2812dea848c5a02910519 | 634 | 0xc756926f08c7a5883f9b992513d055f067530be8980e5be1b3b592787e04675b | 410594 | 8312 | — | — | {"contract":"0xc1a7ce18199b460a8debd53a23dc2668d0c51027"} |
| Solidity corrupted PQ signature reverts (leanSPHINCS) | passed | — | — | — | — | — | — | — | {"rpc_error":"eth_call: server returned an error response: error code 3: execution reverted, data: \"0xfedfa823\""} |
| Native fund Falcon-512 | passed | 0xca253238d3151a9ddbf77ade28669287ea3faecda297f4cf8d17704c84d357fa | 637 | 0x3f4bf9d6fd8c3cb33c536eff6fcaa5cdfe486f10af09830e4c919744e311a61c | 25200 | 120 | — | — | {"funded_address":"0xe174a484cf1877b62b3b167d5374721b2a779dda","funded_wei":"0x16345785d8a0000"} |
| Native Falcon-512 config hash before first transfer | passed | — | — | — | — | — | — | — | {"account":"0xe174a484cf1877b62b3b167d5374721b2a779dda","config_hash":"0x0000000000000000000000000000000000000000000000000000000000000000"} |
| Native Falcon-512 first transfer | passed | 0x581cae303ee638405af040e2f1ebc35351d92e3049583d4a8a6690157a7acd91 | 639 | 0x8f775d5f7b335e50f1f04d35e603d593b198d18362164c9e5a65c3f8b919ed36 | 60128 | 1842 | 1763 | 0 | {"payer":null,"sender":"0xe174a484cf1877b62b3b167d5374721b2a779dda"} |
| Native Falcon-512 config hash after first transfer | passed | — | — | — | — | — | — | — | {"account":"0xe174a484cf1877b62b3b167d5374721b2a779dda","config_hash":"0x6e4ec3a40d04308289dcc6d3e174a484cf1877b62b3b167d5374721b2a779dda"} |
| Native Falcon-512 one signature rejected | passed | 0x509236359b9326f5e94f2bb6c2deab998d2e250410084bdbbe1f06db0468fc71 | — | — | — | 252 | 175 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| Native Falcon-512 updateConfig | passed | 0x29d83a29424aac815fe6c5f93df33207dc4084a23c0eb40bd14d47f1d872325c | 642 | 0x44b02cd6645b1b4c678dedc9ead165f7b12334ea2411a94dcdd39d6f2b367268 | 106564 | 2239 | 1763 | 0 | {"payer":null,"sender":"0xe174a484cf1877b62b3b167d5374721b2a779dda"} |
| Native Falcon-512 old config rejected | passed | 0xe062b6f0d321125ffb5a5c756ff73e85e82f1ed8a1643759ccbadbc0cbce0b3c | — | — | — | 1842 | 1763 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: configuration does not match the stored configuration hash"} |
| Native Falcon-512 new owners accepted | passed | 0xdcf999ab3ed41bb7f46950704f1f7edb85399f1d15a783f0be52947dfdffa3aa | 644 | 0x12110f7ef3204f5b00b99d68933559c87dba6a3c5254b5f267eb7cf85b18aad0 | 60128 | 1842 | 1763 | 0 | {"payer":null,"sender":"0xe174a484cf1877b62b3b167d5374721b2a779dda"} |
| Native fund leanSPHINCS | passed | 0x55690f8b04ac51d0c16091f70f4d4319c3424340ea97e1d7d2f8b077d64c1c2f | 647 | 0xdfaf866472051c9ac79aa92e7d34cd5687d8ed0d22584ff114b5038111bf54f4 | 25200 | 120 | — | — | {"funded_address":"0x6d22cd6a05c5102b87fc74b83b34fbd01794798f","funded_wei":"0x16345785d8a0000"} |
| Native leanSPHINCS config hash before first transfer | passed | — | — | — | — | — | — | — | {"account":"0x6d22cd6a05c5102b87fc74b83b34fbd01794798f","config_hash":"0x0000000000000000000000000000000000000000000000000000000000000000"} |
| Native leanSPHINCS first transfer | passed | 0x23df0a0badf23abd7438afc413d23afc94212f01a78fbfc12966979c806927fe | 650 | 0x05b1245b5007fce39534a13c0ecb84f0a758db34bec709d9e82df66441a88e18 | 162472 | 8052 | 7972 | 0 | {"payer":null,"sender":"0x6d22cd6a05c5102b87fc74b83b34fbd01794798f"} |
| Native leanSPHINCS config hash after first transfer | passed | — | — | — | — | — | — | — | {"account":"0x6d22cd6a05c5102b87fc74b83b34fbd01794798f","config_hash":"0xa74df6653af08396bef5a0186d22cd6a05c5102b87fc74b83b34fbd01794798f"} |
| Native leanSPHINCS one signature rejected | passed | 0x357e55e87f86539778c14944c36421642ba00c53b12a0b6d977da8c8d8cfa208 | — | — | — | 252 | 175 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| Native leanSPHINCS updateConfig | passed | 0x9ef668ab506e5d1f7ad04f9d14705abb8061137f4128515b90f7dc8179fff22c | 654 | 0x5f33aeb4df43c351d31fd1bad036ce9630ee0de739d3a13829e01f8e4a94c117 | 208908 | 8448 | 7972 | 0 | {"payer":null,"sender":"0x6d22cd6a05c5102b87fc74b83b34fbd01794798f"} |
| Native leanSPHINCS old config rejected | passed | 0xdf7268b12bbe3a0834471ad9a0d08a5ba5c18dea256828faf09642907fb76e8b | — | — | — | 8052 | 7972 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: configuration does not match the stored configuration hash"} |
| Native leanSPHINCS new owners accepted | passed | 0x40fab8e843168f7b9a53d695b62160dac368cb45db311ef277f997fdae289c79 | 657 | 0x7b97e755dca05d88eb8c9c0d58a342f4cecfdc458f140af31c8cbf437f15a0ca | 162472 | 8052 | 7972 | 0 | {"payer":null,"sender":"0x6d22cd6a05c5102b87fc74b83b34fbd01794798f"} |
| Follower converges and exposes included transactions | passed | — | — | — | — | — | — | — | {"builder_height":659,"common_block_hash":"0x03574ba663ccccc13811ef71445631dbf47534037f803ae54f3067ac54ed9f75","common_height":659,"follower_height":659,"transactions_checked":23} |
| Read chain summary | passed | — | — | — | — | — | — | — | "see chain summary" |

## Chain summary

```json
{
  "average_block_time_s": 0.2,
  "block_intervals_sampled": 100,
  "chain_id": 84538453,
  "latest_block": 659,
  "latest_timestamp_unix_s": 1796677451,
  "pq_transaction_blocks": [
    {
      "hash": "0xdb33bcd25b2e65ae884a9e25dce71015e8b865c812316fbbba63e918d5e4dd7b",
      "number": 608,
      "size_bytes": 2700,
      "transaction_count": 3
    },
    {
      "hash": "0xe7f433e685021bfd4404fb5fa6f099f6293755776a55ae8a50571f2416bc61cc",
      "number": 611,
      "size_bytes": 8910,
      "transaction_count": 3
    },
    {
      "hash": "0x720c56e6feee854d40079b70f4935c5095bd628692aacebda17f8c1767d18814",
      "number": 613,
      "size_bytes": 2766,
      "transaction_count": 3
    },
    {
      "hash": "0x7424f40cb8ea80a2040e5670f535e9d107114236ab7e8c7e5ed6de32715ec1e7",
      "number": 617,
      "size_bytes": 8975,
      "transaction_count": 3
    },
    {
      "hash": "0xa894d8cb9cfdd55ae2694847882d335f031c5381347cdc444056050b6ba462ab",
      "number": 626,
      "size_bytes": 3174,
      "transaction_count": 3
    },
    {
      "hash": "0xc756926f08c7a5883f9b992513d055f067530be8980e5be1b3b592787e04675b",
      "number": 634,
      "size_bytes": 9350,
      "transaction_count": 3
    },
    {
      "hash": "0x8f775d5f7b335e50f1f04d35e603d593b198d18362164c9e5a65c3f8b919ed36",
      "number": 639,
      "size_bytes": 2880,
      "transaction_count": 3
    },
    {
      "hash": "0x44b02cd6645b1b4c678dedc9ead165f7b12334ea2411a94dcdd39d6f2b367268",
      "number": 642,
      "size_bytes": 3277,
      "transaction_count": 3
    },
    {
      "hash": "0x12110f7ef3204f5b00b99d68933559c87dba6a3c5254b5f267eb7cf85b18aad0",
      "number": 644,
      "size_bytes": 2880,
      "transaction_count": 3
    },
    {
      "hash": "0x05b1245b5007fce39534a13c0ecb84f0a758db34bec709d9e82df66441a88e18",
      "number": 650,
      "size_bytes": 9090,
      "transaction_count": 3
    },
    {
      "hash": "0x5f33aeb4df43c351d31fd1bad036ce9630ee0de739d3a13829e01f8e4a94c117",
      "number": 654,
      "size_bytes": 9486,
      "transaction_count": 3
    },
    {
      "hash": "0x7b97e755dca05d88eb8c9c0d58a342f4cecfdc458f140af31c8cbf437f15a0ca",
      "number": 657,
      "size_bytes": 9090,
      "transaction_count": 3
    }
  ]
}
```
