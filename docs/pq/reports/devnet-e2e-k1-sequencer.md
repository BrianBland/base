# End-to-end run on the devnet: secp256k1 sequencer

Docker devnet on the devbox (AMD Ryzen AI Max+ 395), `zenith` mode, single sequencer signing unsafe blocks with its
secp256k1 key, release images built from `08d114b03b`, 200 ms blocks. Driven by `base-pq e2e` built from
`11a0db1638` against the builder RPC, with a second node as follower. Every step passed on the first run.
Gas used is from receipts; the precompile rows are `eth_call` and `eth_estimateGas`.

| Step | Status | Hash | Block | Block hash | Gas used | Raw bytes | Sender auth bytes | Payer auth bytes | Details |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Wait for PQ activation | passed | — | — | — | — | — | — | — | {"method":"eth_call","output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000201"} |
| Fund Falcon-512 | passed | 0x9c94c6e88cebed3f4f216cb0e04dbedef0a296c81a0431efbf50115b70477e4c | 967 | 0xd56d77fe2493f0e3f1a5d786fa75f0bd94b1658ddc8a08004a3fec29819acfaf | 25200 | 120 | — | — | {"funded_address":"0x02c3285a9cebe2fdf2e51e08b8992f92617f3a07","funded_wei":"0x16345785d8a0000"} |
| Fund leanSPHINCS | passed | 0x3222290fcb13ee70c4f794ed9469296d351e706ab50a4f5be7c1e376319668d1 | 969 | 0x39234dfbc753ddd28b8fc89755d4cd076a235d3910eca44802d264cc75b025d0 | 25200 | 120 | — | — | {"funded_address":"0x746e4575929d2d90af20b3530419e24ea5f9190e","funded_wei":"0x16345785d8a0000"} |
| Fund secp256k1 | passed | 0x109ea9bc5465ca0d957c5d176dc11fbd2320d284dc42b03044621dba1b7c9d74 | 972 | 0x064a83020c3f400c7b507328dc67cdca25f5ba77135cbc3cc550d5e52f214935 | 25200 | 120 | — | — | {"funded_address":"0x30983badfed4127bb880fe3e6a2bf7e7677f5a87","funded_wei":"0x16345785d8a0000"} |
| EIP-1559 baseline | passed | 0x827112bc01f434500919862cebac3f801b9d45d9ed7c217419c3e88d70537e62 | 975 | 0x742887604a9d97d4cee75ceb75e4f9e223d286a8cec1c827f50b374c1c658f4c | 25200 | 112 | — | — | {"sender":"0x30983badfed4127bb880fe3e6a2bf7e7677f5a87"} |
| Bare secp256k1 Base baseline | passed | 0xd00f534d576dcd38f9a8f3bbe5de5818a5787f9e214548756c4a8d24cde573a6 | 977 | 0xf9f2484a9641b9014932fc7ad3f86a6f029aec010a4b0e5b9e484f021740bf17 | 26820 | 122 | 65 | 0 | {"payer":null,"sender":"0x30983badfed4127bb880fe3e6a2bf7e7677f5a87"} |
| Falcon-512 transfer | passed | 0x47b44c24cc22d8a9e38e34f59bf2501581ab16af03ff08a024dae004202a9731 | 980 | 0x3952ddeca1887dcbf99c58d3d1a572584448bfaa3be1e861418dbe3b84d89c08 | 52148 | 1662 | 1583 | 0 | {"payer":null,"sender":"0x02c3285a9cebe2fdf2e51e08b8992f92617f3a07"} |
| leanSPHINCS transfer | passed | 0x614a5869ccbd15e94a5726b03058979aa70a51161f6f39b47bd71ba8548fc21b | 983 | 0xa2b7b132ad0b982fb3bdf89f81c3031ce495d006c857d5a7c8e8e5a0facb1619 | 154492 | 7872 | 7792 | 0 | {"payer":null,"sender":"0x746e4575929d2d90af20b3530419e24ea5f9190e"} |
| Falcon-512 named payer | passed | 0x5b93a186c6e3c022088fc05b8fecd71b40c1eb87a6b82051b939d60b5e50e0ba | 985 | 0x1d080b16f52f30c0c7d98d3b5a77e92fedb57a5ce8f3a6edf53d1512ff0ccf91 | 59848 | 1728 | 65 | 1583 | {"payer":"0x02c3285a9cebe2fdf2e51e08b8992f92617f3a07","sender":"0x30983badfed4127bb880fe3e6a2bf7e7677f5a87"} |
| leanSPHINCS named payer | passed | 0x2971d77980e2e434420b97d2ce3d7831dd8f9d3140b997b7fc3c046e1a6728d5 | 988 | 0x627f2049ff501486ac476ada768425923659a1ee13d46252c79929434e4675a2 | 162192 | 7937 | 65 | 7792 | {"payer":"0x746e4575929d2d90af20b3530419e24ea5f9190e","sender":"0x30983badfed4127bb880fe3e6a2bf7e7677f5a87"} |
| Falcon-512 corrupted signature rejected | passed | 0xa58bcee1950871c0f63fdec75ef6e556e79254eaf3962b8aaf303d94bc187dff | — | — | — | 1662 | 1583 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| leanSPHINCS corrupted signature rejected | passed | 0x89f6e54ba372276a74d7882a403b5da138cb6f7aecabb7346501e9e0d1d78abd | — | — | — | 7872 | 7792 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| Falcon-512 verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":84033,"input_bytes":1595,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000201"} |
| Falcon-512 verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":84033,"input_bytes":1595,"output":"0x","precompile":"0x0000000000000000000000000000000000000201"} |
| leanSPHINCS verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":335157,"input_bytes":7804,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000202"} |
| leanSPHINCS verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":335157,"input_bytes":7804,"output":"0x","precompile":"0x0000000000000000000000000000000000000202"} |
| Solidity deploy Falcon-512 | passed | 0x066a24cdf5b1b6801bc935a48c504ca42d11ad36bc65418ee47ec085cead804c | 992 | 0xee20e2e41ae7dd02e39fd04285d3e5b25a1b2c711f45fc4af0261f822db0b1bc | 946088 | 4249 | — | — | {"contract":"0x621c7e129f416c59046a5efdccc756dc4360b43f"} |
| Solidity fund Falcon-512 | passed | 0x38992ee8effb5f62f19a29b73fb6914dc73115d9511c70d7dbc0bedc54543f2e | 995 | 0x2ffec90db7e6ccdb1607cd36f733dcc0a30d2b4d415747eb329486167bd96178 | 25464 | 120 | — | — | {"funded_address":"0x621c7e129f416c59046a5efdccc756dc4360b43f","funded_wei":"0x16345785d8a0000"} |
| Solidity execute Falcon-512 | passed | 0xe8c4caabe9558313f691042b9104d8de95166053e82ea77ae9c0c6694a308bde | 997 | 0x378544aca179309c5f88d5ebf4cd0742d83ea15201673097ea88ca68df015558 | 116199 | 2136 | — | — | {"contract":"0x621c7e129f416c59046a5efdccc756dc4360b43f"} |
| Solidity corrupted PQ signature reverts (Falcon-512) | passed | — | — | — | — | — | — | — | {"rpc_error":"eth_call: server returned an error response: error code 3: execution reverted, data: \"0xfedfa823\""} |
| Solidity deploy leanSPHINCS | passed | 0xfe2b1363d6e96bece0f4b77c9ccd6d84f24b164ee89ae4d1f9f2272a47df9f98 | 1000 | 0x8be8457e81d5349cd23dec834f07a04ed4657a4e08df3d250a64f2b7770aca57 | 946119 | 4249 | — | — | {"contract":"0xed49e414eda218b7a47ea7b1ff3c9febc855eafb"} |
| Solidity fund leanSPHINCS | passed | 0xf73bfc4cf44baa5f7d80c163f3d18e3c67065046d9e39b3af893a60118db49e2 | 1002 | 0x51149c4336a49f8ea7b1eede6fe8cdd0e73143040c5c3db87a95e901d74a46f9 | 25464 | 120 | — | — | {"funded_address":"0xed49e414eda218b7a47ea7b1ff3c9febc855eafb","funded_wei":"0x16345785d8a0000"} |
| Solidity execute leanSPHINCS | passed | 0x3ab3df03d02cd6b80f4d754fc1bcd85de2133877ecaf96734fc665af0a4d36ac | 1006 | 0x2720c985d38f1b98c1a5f3769629a43a3b8ce04f66ae2364c73dd4fb3b09af74 | 410122 | 8312 | — | — | {"contract":"0xed49e414eda218b7a47ea7b1ff3c9febc855eafb"} |
| Solidity corrupted PQ signature reverts (leanSPHINCS) | passed | — | — | — | — | — | — | — | {"rpc_error":"eth_call: server returned an error response: error code 3: execution reverted, data: \"0xfedfa823\""} |
| Native fund Falcon-512 | passed | 0x858ad1d6ef63fbf1f01baa0c80177dd8b5d1e75231163d6166a32347012d2136 | 1009 | 0x1b0acf3b536e475bcf617c1934a5b046596a1059f2bd28243c8ab283c5f2e44b | 25200 | 120 | — | — | {"funded_address":"0xadd27d7a851498a6e7241dac5f4683b0b3abbaa5","funded_wei":"0x16345785d8a0000"} |
| Native Falcon-512 config hash before first transfer | passed | — | — | — | — | — | — | — | {"account":"0xadd27d7a851498a6e7241dac5f4683b0b3abbaa5","config_hash":"0x0000000000000000000000000000000000000000000000000000000000000000"} |
| Native Falcon-512 first transfer | passed | 0x25c5b824f2361be64ea67961255a460e73a00ea86cce5349860484479240225f | 1011 | 0xa7d3354e87100091e4478d6ad906f17dce39650100bba43b7a3eab82090bbba4 | 60128 | 1842 | 1763 | 0 | {"payer":null,"sender":"0xadd27d7a851498a6e7241dac5f4683b0b3abbaa5"} |
| Native Falcon-512 config hash after first transfer | passed | — | — | — | — | — | — | — | {"account":"0xadd27d7a851498a6e7241dac5f4683b0b3abbaa5","config_hash":"0xd82cfbdeaa1853440551ca6eadd27d7a851498a6e7241dac5f4683b0b3abbaa5"} |
| Native Falcon-512 one signature rejected | passed | 0x9bd009f648df6762f8c49c77f7816e3502b8319caf0812e75956117408c1f9c2 | — | — | — | 252 | 175 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| Native Falcon-512 updateConfig | passed | 0x12b488fec60e91144cefbc1588b86bb88e8cec3b6a4feedbfb44868fbdfb5efe | 1014 | 0x8379514565c800884c05f94c2e48d9b1752541a1acdf72454be1c13cbbb352fe | 106564 | 2239 | 1763 | 0 | {"payer":null,"sender":"0xadd27d7a851498a6e7241dac5f4683b0b3abbaa5"} |
| Native Falcon-512 old config rejected | passed | 0xe5f60a8479a1cdc5b38c99ee6695bc9eb584573163c56e0e4298196db987eb6d | — | — | — | 1842 | 1763 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: configuration does not match the stored configuration hash"} |
| Native Falcon-512 new owners accepted | passed | 0xb3efeefdd8d75b10fa83a5f6e2852e8987637b5fea66f07fcbbf846efa17c4da | 1016 | 0xe0b2fb7174c46cb7cd5410be87fd030925d90001bba51a08d74c221564b26208 | 60128 | 1842 | 1763 | 0 | {"payer":null,"sender":"0xadd27d7a851498a6e7241dac5f4683b0b3abbaa5"} |
| Native fund leanSPHINCS | passed | 0x9a8181ad013f3e2b3a6b8713817f24dd047986edd6f60c62f9fa65f033640d4b | 1019 | 0xe4861628a014918459713bf9ddc478e7efbd4c466e21147d4f0f20c000f67cb7 | 25200 | 120 | — | — | {"funded_address":"0xf2c112bb46d541679db8195de7ff4d30397f548d","funded_wei":"0x16345785d8a0000"} |
| Native leanSPHINCS config hash before first transfer | passed | — | — | — | — | — | — | — | {"account":"0xf2c112bb46d541679db8195de7ff4d30397f548d","config_hash":"0x0000000000000000000000000000000000000000000000000000000000000000"} |
| Native leanSPHINCS first transfer | passed | 0xc42b22342d744bf9e22d716ba11f8324355c86f4c44064ba9609ad122b3085ee | 1022 | 0x9d3602796fb91a467b366ec5fc93e77b2baa5433c0831699cef06b7cceac6921 | 162472 | 8052 | 7972 | 0 | {"payer":null,"sender":"0xf2c112bb46d541679db8195de7ff4d30397f548d"} |
| Native leanSPHINCS config hash after first transfer | passed | — | — | — | — | — | — | — | {"account":"0xf2c112bb46d541679db8195de7ff4d30397f548d","config_hash":"0xdb7c7f9ffa2f96a10e236804f2c112bb46d541679db8195de7ff4d30397f548d"} |
| Native leanSPHINCS one signature rejected | passed | 0x0069fff7bcd56d479d3b28f97326782b4e87fc221b24a267d15f7340565ebfb5 | — | — | — | 252 | 175 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| Native leanSPHINCS updateConfig | passed | 0xff4285ef2e594e7cc783102d8686de542241b753c1384150bc109983ee7f496e | 1026 | 0xdfdb6a7e84d1903f9308793f23137f66c4925c247258ed3f7ddacef86b778a17 | 208908 | 8448 | 7972 | 0 | {"payer":null,"sender":"0xf2c112bb46d541679db8195de7ff4d30397f548d"} |
| Native leanSPHINCS old config rejected | passed | 0xea6124fce209397bef6d8d7c625056f74534c0c5858e8ddd1fc8c8324d89c703 | — | — | — | 8052 | 7972 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: configuration does not match the stored configuration hash"} |
| Native leanSPHINCS new owners accepted | passed | 0x3a0343ea8e412d723519198745bba9a4026ec2938e21855d72882ba1fd260009 | 1030 | 0xb51de9703315e31b03b4aea2092aab19de5399f4880bf63ee94a38a861622730 | 162472 | 8052 | 7972 | 0 | {"payer":null,"sender":"0xf2c112bb46d541679db8195de7ff4d30397f548d"} |
| Follower converges and exposes included transactions | passed | — | — | — | — | — | — | — | {"builder_height":1031,"common_block_hash":"0x78308681aef70dec9c32257b4a149f33f5964fff148592382cce4f6270bc0ea6","common_height":1031,"follower_height":1031,"transactions_checked":23} |
| Read chain summary | passed | — | — | — | — | — | — | — | "see chain summary" |

## Chain summary

```json
{
  "average_block_time_s": 0.2,
  "block_intervals_sampled": 100,
  "chain_id": 84538453,
  "latest_block": 1031,
  "latest_timestamp_unix_s": 1796677194,
  "pq_transaction_blocks": [
    {
      "hash": "0x3952ddeca1887dcbf99c58d3d1a572584448bfaa3be1e861418dbe3b84d89c08",
      "number": 980,
      "size_bytes": 2700,
      "transaction_count": 3
    },
    {
      "hash": "0xa2b7b132ad0b982fb3bdf89f81c3031ce495d006c857d5a7c8e8e5a0facb1619",
      "number": 983,
      "size_bytes": 8910,
      "transaction_count": 3
    },
    {
      "hash": "0x1d080b16f52f30c0c7d98d3b5a77e92fedb57a5ce8f3a6edf53d1512ff0ccf91",
      "number": 985,
      "size_bytes": 2766,
      "transaction_count": 3
    },
    {
      "hash": "0x627f2049ff501486ac476ada768425923659a1ee13d46252c79929434e4675a2",
      "number": 988,
      "size_bytes": 8975,
      "transaction_count": 3
    },
    {
      "hash": "0x378544aca179309c5f88d5ebf4cd0742d83ea15201673097ea88ca68df015558",
      "number": 997,
      "size_bytes": 3174,
      "transaction_count": 3
    },
    {
      "hash": "0x2720c985d38f1b98c1a5f3769629a43a3b8ce04f66ae2364c73dd4fb3b09af74",
      "number": 1006,
      "size_bytes": 9350,
      "transaction_count": 3
    },
    {
      "hash": "0xa7d3354e87100091e4478d6ad906f17dce39650100bba43b7a3eab82090bbba4",
      "number": 1011,
      "size_bytes": 2880,
      "transaction_count": 3
    },
    {
      "hash": "0x8379514565c800884c05f94c2e48d9b1752541a1acdf72454be1c13cbbb352fe",
      "number": 1014,
      "size_bytes": 3277,
      "transaction_count": 3
    },
    {
      "hash": "0xe0b2fb7174c46cb7cd5410be87fd030925d90001bba51a08d74c221564b26208",
      "number": 1016,
      "size_bytes": 2880,
      "transaction_count": 3
    },
    {
      "hash": "0x9d3602796fb91a467b366ec5fc93e77b2baa5433c0831699cef06b7cceac6921",
      "number": 1022,
      "size_bytes": 9090,
      "transaction_count": 3
    },
    {
      "hash": "0xdfdb6a7e84d1903f9308793f23137f66c4925c247258ed3f7ddacef86b778a17",
      "number": 1026,
      "size_bytes": 9486,
      "transaction_count": 3
    },
    {
      "hash": "0xb51de9703315e31b03b4aea2092aab19de5399f4880bf63ee94a38a861622730",
      "number": 1030,
      "size_bytes": 9090,
      "transaction_count": 3
    }
  ]
}
```
