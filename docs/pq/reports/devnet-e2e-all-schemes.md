# End-to-end run on the devnet: every scheme and M-of-N accounts

Docker devnet on the devbox (AMD Ryzen AI Max+ 395), `zenith` mode, 200 ms blocks, single sequencer signing
unsafe blocks with a Falcon-512 key, batcher data throttle off, L2 gas limit 400,000,000. Release images and
`base-pq` built from `4548be9e17`. All 63 runner steps passed, none failed.

New in this run, against the earlier 42-step runs:

- SLH-DSA-SHA2-128s and P-521 (classical) as transaction senders and named payers, a corrupted signature of
  each rejected by the pool, and their verify precompiles.
- A 2-of-3 configurable account whose owners are Falcon-512, SLH-DSA-SHA2-128s and P-521: each pair accepted,
  one signature rejected ("signer weights do not reach the threshold"), all three rejected ("superfluous
  signature: the threshold is met without one signer").
- A weighted account (weights 2, 1, 1, threshold 2): the heavy owner alone accepted, heavy plus light rejected
  as superfluous.

Gas figures use the constants in the code at this commit: leanSPHINCS verification is still priced at
6,000, and SLH-DSA (103,000) and P-521 (101,000) carry their first, laptop-derived prices; they were
later repriced to 175,000 and 161,000.

The runner passed again, 63 of 63, after the devnet was rebuilt at `58d4766f47` (leanSPHINCS verification
priced at 17,000 gas); the table below is from the first run.

It passed a third time, 63 of 63, at `bd9e695d83`, with SLH-DSA-SHA2-128s verification repriced to 175,000
gas and P-521 to 161,000. At that commit, on Linux: the workspace-wide compile check, the tests of every
crate this work touches (including the node CLI's), and the aggregator's locked build all passed.

## Playground in a browser

Headless Chrome driving the local playground against the devnet at `58d4766f47`, one run:

- **Send tab**, each transfer to a new address: Falcon-512 success (76,576 gas), SLH-DSA-SHA2-128s success
  (277,776), P-521 success (152,752), with the secp256k1 comparison transfer succeeding each time. Before
  `4548be9e17` these reverted: the gas limit did not cover creating the recipient.
- **M-of-N tab**, a 2-of-3 account of Falcon-512, SLH-DSA-SHA2-128s and P-521:

| Signers | Auth blob | Signing | Result | Gas used |
|---|---|---|---|---|
| Falcon-512 + P-521 | 1,941 B | 6.4 ms | success | 205,388 |
| Falcon-512 + SLH-DSA | 9,631 B | 697 ms | success | 330,428 |
| P-521 alone | 354 B | 3.6 ms | rejected by the node | |
| all three | | | refused by the page | |

- **Rotation** with `updateConfig`, signed by Falcon-512 + P-521, to secp256k1 (weight 2) and Falcon-512
  (weight 1) with threshold 2: succeeded. Afterwards secp256k1 alone was accepted (56,132 gas), secp256k1
  plus Falcon-512 was refused by the page as superfluous, and Falcon-512 alone was rejected by the node.

Each transfer went to a new address, so each gas figure includes 25,000 for creating it.

## Runner report


| Step | Status | Hash | Block | Block hash | Gas used | Raw bytes | Sender auth bytes | Payer auth bytes | Details |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Wait for PQ activation | passed | — | — | — | — | — | — | — | {"method":"eth_call","output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000201"} |
| Fund Falcon-512 | passed | 0x0b3332aa521f4c9a1be4ad5a6a55639235e46689c3a9c107a7fdc592c517637c | 438 | 0xa719cbe3a251742fe10436a83f4a17eac590a8140412626a35f20cdc04b4fb77 | 25200 | 120 | — | — | {"funded_address":"0x40221fa59df2730cbab67216585d6d04c0bfc259","funded_wei":"0x16345785d8a0000"} |
| Fund leanSPHINCS | passed | 0x9076f52d0c79651b80a7e9709ea7aa60946eac8b47ea007b12c2d75fd261ba1c | 441 | 0x6993f2e8f4cb5d68adfc0b964b71dfd81b65c7d110732f0bd0b9433fd3bfcb25 | 25200 | 120 | — | — | {"funded_address":"0x57a626bd160ee5d134ddb9442404ce61e2235859","funded_wei":"0x16345785d8a0000"} |
| Fund SLH-DSA-SHA2-128s | passed | 0xe006b3d6f2d180ac86ec41ffd3e1347c2c130a549a247dc8f57ba77115c9d30b | 443 | 0x5ae68a9919c5214038328d07f9124a1ababd25f60f5dce75c9c1d7134df3dca2 | 25200 | 120 | — | — | {"funded_address":"0xbaf31dbba66dc39d20f2586f02c3e0327f87da93","funded_wei":"0x16345785d8a0000"} |
| Fund P-521 (classical, not post-quantum) | passed | 0x04aa420400d52aa8362c9e07dcf63523fb5ed318ab4c7d90f3a2847acf06a2b7 | 446 | 0xfd512bcd20584343e4b80b697752316a4e5c75c6134a3937f562fcbfa81dfb83 | 25200 | 120 | — | — | {"funded_address":"0xe55d03a9e6d30b93394afc8ef2fddce789d3db29","funded_wei":"0x16345785d8a0000"} |
| Fund secp256k1 | passed | 0x13d1592d6bfb9aa875b2761f8ede839875452a4c0b2602383d2d6c1a88c00df8 | 448 | 0x86897815c00e064cc37ca92f09efd10f3ce4e99a0dfd576cc89280a62c066f64 | 25200 | 120 | — | — | {"funded_address":"0xe2dfeb2aee17b2796974abaf3dc7dcc1edf36dd3","funded_wei":"0x16345785d8a0000"} |
| EIP-1559 baseline | passed | 0x76cc464b2bd2f14e894c760a1b9733af32edaf844d078a25dfc15fc2329bc20d | 451 | 0x7de0da2b4aa9b6598ad2fee8d3035703ccff411b5623ce99b8a14260175eed6d | 25200 | 112 | — | — | {"sender":"0xe2dfeb2aee17b2796974abaf3dc7dcc1edf36dd3"} |
| Bare secp256k1 Base baseline | passed | 0xb512b28739a3604147457588ea5b3f8f1dc51108eaf04def7f9e5e63fb456592 | 453 | 0xf3cbf01511d90b2491eaac535f1c2a10b5771250fb06ce8467d88e590e34da9e | 26820 | 122 | 65 | 0 | {"payer":null,"sender":"0xe2dfeb2aee17b2796974abaf3dc7dcc1edf36dd3"} |
| Falcon-512 transfer | passed | 0x9cc3a3fd291c1f57ca4f22d5e01c8f42eee443ef4e1e272ea0dcca6c124f5633 | 456 | 0xad7e71445fecd8d864c53f3e90122d596412857be42f47c66834ae04cf41b946 | 52148 | 1662 | 1583 | 0 | {"payer":null,"sender":"0x40221fa59df2730cbab67216585d6d04c0bfc259"} |
| leanSPHINCS transfer | passed | 0x8dc89974b7e10a455b4a97bf0ac8a5ecf8b4e85765a929c10538f91a12938d6e | 459 | 0xad3345a37449a0f3d6f598404b4da98f63e88e9e80ccb7cf6d9630ddc94e4f4a | 154492 | 7872 | 7792 | 0 | {"payer":null,"sender":"0x57a626bd160ee5d134ddb9442404ce61e2235859"} |
| SLH-DSA-SHA2-128s transfer | passed | 0xa5295dd761a333a29f551e5ca00c04520cbaea4b5ea951f6fc823f9b0878f0f3 | 463 | 0xbe88c9301828d03d67aaa7d21fa36a9bcc1abbb8a0c8fed573c544c13246c1ed | 253348 | 7988 | 7908 | 0 | {"payer":null,"sender":"0xbaf31dbba66dc39d20f2586f02c3e0327f87da93"} |
| P-521 (classical, not post-quantum) transfer | passed | 0x3ddeb45182910aa4f035db13ba68035cfbfc77b14eb64d09e64af6e17339bb35 | 465 | 0x8f31b7125e3707340dc693826cc4a115eb28045a184106d3330e1a19f088aacc | 128324 | 298 | 219 | 0 | {"payer":null,"sender":"0xe55d03a9e6d30b93394afc8ef2fddce789d3db29"} |
| Falcon-512 named payer | passed | 0x78da91383bc4482ff70b3c992501c4dac98864028517105ea8ed64c628647403 | 468 | 0x5d8232f5b59cc70c6c6dc43e4f131adcbd379b83035327c83bac513dd7e9f10a | 59848 | 1728 | 65 | 1583 | {"payer":"0x40221fa59df2730cbab67216585d6d04c0bfc259","sender":"0xe2dfeb2aee17b2796974abaf3dc7dcc1edf36dd3"} |
| leanSPHINCS named payer | passed | 0x31a5c6302201bf73b7f099c5ce833fec9588bd5214186a85dc5f38e40c800ac5 | 471 | 0x30079f3f08d6ca2a2e794ddde37b35da78b35a252ae0b48d023e0d149df69bee | 162192 | 7937 | 65 | 7792 | {"payer":"0x57a626bd160ee5d134ddb9442404ce61e2235859","sender":"0xe2dfeb2aee17b2796974abaf3dc7dcc1edf36dd3"} |
| SLH-DSA-SHA2-128s named payer | passed | 0x49a279469f9f5f2ef57b3423965260bf3e630413b63da93dc9695c02028d700d | 475 | 0xfdd87b2bdad7214399139a8db65d1342d43168ca48ae57f3cefc1081f35d51c7 | 261048 | 8053 | 65 | 7908 | {"payer":"0xbaf31dbba66dc39d20f2586f02c3e0327f87da93","sender":"0xe2dfeb2aee17b2796974abaf3dc7dcc1edf36dd3"} |
| P-521 (classical, not post-quantum) named payer | passed | 0x8d6ee4dc2fc58d4626657039c45e3e7e3a8a36db1218ba73b8a0344a31d1de45 | 477 | 0x28b38808f0069c6f9dfb2b9530682766320b513226e6bd6317b16c9db28b2bfd | 136024 | 363 | 65 | 219 | {"payer":"0xe55d03a9e6d30b93394afc8ef2fddce789d3db29","sender":"0xe2dfeb2aee17b2796974abaf3dc7dcc1edf36dd3"} |
| Falcon-512 corrupted signature rejected | passed | 0x7c73d4b7f2db37d35d81ace81839a4ac4fee5b1fdd8a4b8c0a432934888dac7f | — | — | — | 1662 | 1583 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| leanSPHINCS corrupted signature rejected | passed | 0xc6eb715e672d642b812076e368790de199c97b3dfaace4a3e6bc6c6eb7cbd075 | — | — | — | 7872 | 7792 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| SLH-DSA-SHA2-128s corrupted signature rejected | passed | 0x905f50ae3914c80785612fb4a8c84824f1f9649bbb36bb7b47453c956090278f | — | — | — | 7988 | 7908 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| P-521 (classical, not post-quantum) corrupted signature rejected | passed | 0xa9e797debc37558f1c0cca93705afd5f4d8f12f0904fde3b42f25e021fb48525 | — | — | — | 298 | 219 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| Falcon-512 verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":84334,"input_bytes":1595,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000201"} |
| Falcon-512 verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":84334,"input_bytes":1595,"output":"0x","precompile":"0x0000000000000000000000000000000000000201"} |
| leanSPHINCS verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":334945,"input_bytes":7804,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000202"} |
| leanSPHINCS verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":334945,"input_bytes":7804,"output":"0x","precompile":"0x0000000000000000000000000000000000000202"} |
| SLH-DSA-SHA2-128s verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":339713,"input_bytes":7920,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000203"} |
| SLH-DSA-SHA2-128s verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":339713,"input_bytes":7920,"output":"0x","precompile":"0x0000000000000000000000000000000000000203"} |
| P-521 (classical, not post-quantum) verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":126344,"input_bytes":231,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000205"} |
| P-521 (classical, not post-quantum) verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":126356,"input_bytes":231,"output":"0x","precompile":"0x0000000000000000000000000000000000000205"} |
| Solidity deploy Falcon-512 | passed | 0x1cbd25a31254a4af51ee739923344653c8405e5167106c99907dc7ae7865d018 | 484 | 0xb5c76ed5fd8367146152e6035b5558c36b9f39dbd6f22d0e57690547c2727e11 | 946088 | 4249 | — | — | {"contract":"0x5a68bf8b05f72f11a10336b02ec74032e8d486e5"} |
| Solidity fund Falcon-512 | passed | 0x97c1c25822e98e97892dafbba7078c6a084923c1e2d4d0acda6f3573bee8f4dd | 486 | 0x6c9904d10110a8b6bc4becd64099b3a146dd5672732814f481b91209ba553941 | 25464 | 120 | — | — | {"funded_address":"0x5a68bf8b05f72f11a10336b02ec74032e8d486e5","funded_wei":"0x16345785d8a0000"} |
| Solidity execute Falcon-512 | passed | 0x7d42ac2fc8137073ecbcb5d8be705e077f8176f329e048aeb93dc5e909e3fb84 | 489 | 0x9d92719af7b194fb539dac7202ce4697cc1a13618161c2b12ca42b8b5705cc2b | 116184 | 2136 | — | — | {"contract":"0x5a68bf8b05f72f11a10336b02ec74032e8d486e5"} |
| Solidity corrupted PQ signature reverts (Falcon-512) | passed | — | — | — | — | — | — | — | {"rpc_error":"eth_call: server returned an error response: error code 3: execution reverted, data: \"0xfedfa823\""} |
| Solidity deploy leanSPHINCS | passed | 0x8f690963fea71b5e653ce9383d86266d832e4a919e942e7f20699bf1736b7f4d | 491 | 0x87fe3b7d410f5c24909fe83b847cdd7cd62934df7db337fbfbc86f1f6f1cfd44 | 946119 | 4249 | — | — | {"contract":"0x084d6fa269777934f679c2e092cba1844015eff9"} |
| Solidity fund leanSPHINCS | passed | 0x50e1d3e6870af6b848277fd421c527216bfa1560b9771ebef6ddb4c6e67d3e86 | 494 | 0x90274396efbda1fdf1a84de51b4b831b94c6b2ba1e56eee4d6faa153e78c7e47 | 25464 | 120 | — | — | {"funded_address":"0x084d6fa269777934f679c2e092cba1844015eff9","funded_wei":"0x16345785d8a0000"} |
| Solidity execute leanSPHINCS | passed | 0xd3332b1880d0b234e0c37642727561d06a585c302bc8f6eba7078b7be4c13e6e | 497 | 0xaf32062f842becc9e9e663978db7642055cfb5474d7a0004970cce3a090de227 | 410304 | 8312 | — | — | {"contract":"0x084d6fa269777934f679c2e092cba1844015eff9"} |
| Solidity corrupted PQ signature reverts (leanSPHINCS) | passed | — | — | — | — | — | — | — | {"rpc_error":"eth_call: server returned an error response: error code 3: execution reverted, data: \"0xfedfa823\""} |
| Native fund Falcon-512 | passed | 0x6e721af4334422ffb931bc2b279ef52cbe3e1607046319fa572bb4957eac6823 | 500 | 0xcb608b666e9123d831588393f39809addc7c31637e9c12e2c73b33b7fe02a1b1 | 25200 | 120 | — | — | {"funded_address":"0x5d817bc1981516e9e20fe8d5451112703d03af0b","funded_wei":"0x16345785d8a0000"} |
| Native Falcon-512 config hash before first transfer | passed | — | — | — | — | — | — | — | {"account":"0x5d817bc1981516e9e20fe8d5451112703d03af0b","config_hash":"0x0000000000000000000000000000000000000000000000000000000000000000"} |
| Native Falcon-512 first transfer | passed | 0xa9d14a75bd1d50fe6e4854bd6be51a26e56cbd25705e894112d649cb2b405cb4 | 503 | 0x5aca0f9ef1c7d1772f42c788cc6476eac20081cbb1a52f73b78fefeb72b00174 | 80128 | 1843 | 1763 | 0 | {"payer":null,"sender":"0x5d817bc1981516e9e20fe8d5451112703d03af0b"} |
| Native Falcon-512 config hash after first transfer | passed | — | — | — | — | — | — | — | {"account":"0x5d817bc1981516e9e20fe8d5451112703d03af0b","config_hash":"0xf62d0a1ce1f59721507b1fac5d817bc1981516e9e20fe8d5451112703d03af0b"} |
| Native Falcon-512 one signature rejected | passed | 0x87d1a43c4dce9148eb46dbb60840e885b4ac76d4b02a5a2857d6f5789c208055 | — | — | — | 252 | 175 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| Native Falcon-512 updateConfig | passed | 0x1f0eba53a2bfa7730f3f4fb605d92be27ea023f4da9d5f3352cbfc41f3c3d105 | 505 | 0xc1e860d912a801d392124e93d20e4b0b657d1f2e27bf3adf18048dac187e7032 | 126564 | 2239 | 1763 | 0 | {"payer":null,"sender":"0x5d817bc1981516e9e20fe8d5451112703d03af0b"} |
| Native Falcon-512 old config rejected | passed | 0x32ac88b55b277eb12cc0e39ee4f3a5816a7e91cbb85c8f97ac975cbf63ca9c9d | — | — | — | 1843 | 1763 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: configuration does not match the stored configuration hash"} |
| Native Falcon-512 new owners accepted | passed | 0x1250964286534953edb8d47c15f432978733f5eb712e9135075ffd5b381f913b | 508 | 0x5a7f41de933b534697b90ddc80c63e08563c2f1232cd3a7b5112ea2dbf1816c9 | 60128 | 1842 | 1763 | 0 | {"payer":null,"sender":"0x5d817bc1981516e9e20fe8d5451112703d03af0b"} |
| Native fund leanSPHINCS | passed | 0x2ed0536e8ea00b4c6d4c7eb53e915c0ac0d0d22f7501dabbb64d8bc5fdfa96ae | 510 | 0xd1467cc87bbf7c5b920d70b4120a75e03204085b7f2792e599f6d8db87db0877 | 25200 | 120 | — | — | {"funded_address":"0x2a11f1b6f2ec0cef0b4e4fd4e38711dbcb57433d","funded_wei":"0x16345785d8a0000"} |
| Native leanSPHINCS config hash before first transfer | passed | — | — | — | — | — | — | — | {"account":"0x2a11f1b6f2ec0cef0b4e4fd4e38711dbcb57433d","config_hash":"0x0000000000000000000000000000000000000000000000000000000000000000"} |
| Native leanSPHINCS first transfer | passed | 0xc5bc2b4f512c9040c5e390d19a4c0d009b718d60638269447719aef326fdf6ef | 513 | 0xe5a27c8f71851578fb28925064806079b38129d2e95bedd3f576c4a1143990d5 | 182472 | 8052 | 7972 | 0 | {"payer":null,"sender":"0x2a11f1b6f2ec0cef0b4e4fd4e38711dbcb57433d"} |
| Native leanSPHINCS config hash after first transfer | passed | — | — | — | — | — | — | — | {"account":"0x2a11f1b6f2ec0cef0b4e4fd4e38711dbcb57433d","config_hash":"0xde9b4419937b9daab55c10cd2a11f1b6f2ec0cef0b4e4fd4e38711dbcb57433d"} |
| Native leanSPHINCS one signature rejected | passed | 0x916ac1b3dd709d65c0d3ee5ba7e10f7bf25095f759df27950000d0ff13babd2f | — | — | — | 252 | 175 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| Native leanSPHINCS updateConfig | passed | 0xb9caaaa2b9ba709c20d40ae4b36de1bf0ccfb806e0e104bc9296dcfa9738ea9e | 517 | 0x7a1200af8d0ad9337db6376ab8e44f940ed43e691dbc1f244fa6205109001ac9 | 228908 | 8448 | 7972 | 0 | {"payer":null,"sender":"0x2a11f1b6f2ec0cef0b4e4fd4e38711dbcb57433d"} |
| Native leanSPHINCS old config rejected | passed | 0xe97d483c05dae0ea947da2394796bcb0c110ee032c497becdb01ead9c5a48c5f | — | — | — | 8052 | 7972 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: configuration does not match the stored configuration hash"} |
| Native leanSPHINCS new owners accepted | passed | 0x4529b3ce58de14ebb933f49237e35a43450cab49713353bbe25ed40245dd4829 | 521 | 0xf1900a6757d44fdb1cda6827358c0762caffb3ee09053df2e80cf39154e2a32c | 162472 | 8052 | 7972 | 0 | {"payer":null,"sender":"0x2a11f1b6f2ec0cef0b4e4fd4e38711dbcb57433d"} |
| M-of-N 2-of-3 fund | passed | 0x494e04c455c054bb5e84c893b11bad4e2fade9a752acc29e538b53c0b71ad5f7 | 523 | 0xe1f472b7f177c87749bf4d798c9880333b7fcf5aeda76c7e2fc2342d61e589a2 | 25200 | 120 | — | — | {"funded_address":"0x252708353488555baf8ed39dbc965edce963dec7","funded_wei":"0x16345785d8a0000"} |
| M-of-N 2-of-3 Falcon-512 + SLH-DSA-SHA2-128s accepted | passed | 0x4e6724b238b26b7ec91a46de81e811499d4f836bd03b7ea04f9dbe04fbab4ad1 | 527 | 0x60b1117820911c3bb653897ecc1f7cda060f81298b5266cf578f9db0b5b3dc54 | 306016 | 9711 | 9631 | 0 | {"payer":null,"sender":"0x252708353488555baf8ed39dbc965edce963dec7"} |
| M-of-N 2-of-3 SLH-DSA-SHA2-128s + P-521 (classical, not post-quantum) accepted | passed | 0xada7492c4a414a84bc0a26a8c47e292b1657ac128b6aa07b12c3386ecb93ea4f | 530 | 0x629b1018939f5bd9f5dbcf67aaf77a36ec1961f4c0218f2824816f3642df7a39 | 382176 | 8346 | 8266 | 0 | {"payer":null,"sender":"0x252708353488555baf8ed39dbc965edce963dec7"} |
| M-of-N 2-of-3 Falcon-512 + P-521 (classical, not post-quantum) accepted | passed | 0xb11fe91a043af75320c9515d51a181cc81b4d26441b0de027aa9bc959e0df84b | 533 | 0xd241f9400d8356e31c6b19b625adf58562210098b8676498651b41d521c8330d | 180976 | 2021 | 1941 | 0 | {"payer":null,"sender":"0x252708353488555baf8ed39dbc965edce963dec7"} |
| M-of-N 2-of-3 P-521 (classical, not post-quantum) alone rejected | passed | 0x9c982e074b35e99a6bf7c34fd40630a76d5cb3f2a1945a093d10e9d0592cf520 | — | — | — | 434 | 354 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| M-of-N 2-of-3 all three rejected as non-minimal | passed | 0x52fd98bb0e9ec0b347340ddddb68fbca0d3f15c36d867d661932e506056edc27 | — | — | — | 9932 | 9852 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: superfluous signature: the threshold is met without one signer"} |
| M-of-N weighted 2,1,1 fund | passed | 0x7a3b4db9d4d9eca247b4cd0b96d83cdd220871ec643f9a70ca7b46e16d269cbb | 537 | 0x4edcee6a1ccaf496538cf217cc190376f751e274ce614663d244e2cdb81a4372 | 25200 | 120 | — | — | {"funded_address":"0x50e0a1925e0ca287ed3db9ed91fe13ca3f65989c","funded_wei":"0x16345785d8a0000"} |
| M-of-N weighted heavy owner alone accepted | passed | 0xd2a289439e45a76a66474be4a28eea3e66586d4c378e4c95cf6c908b2e88930b | 539 | 0x8b60de579e99ee326c20541af7c743c08ed042b7b4492105fd7c3aba853a8384 | 52104 | 277 | 199 | 0 | {"payer":null,"sender":"0x50e0a1925e0ca287ed3db9ed91fe13ca3f65989c"} |
| M-of-N weighted heavy + light rejected as non-minimal | passed | 0x8686b88445492db354a850256e284a283ba7e6855ad511709cfd15742d9bc05e | — | — | — | 1867 | 1787 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: superfluous signature: the threshold is met without one signer"} |
| Follower converges and exposes included transactions | passed | — | — | — | — | — | — | — | {"builder_height":541,"common_block_hash":"0xcad4035052a80b01a663a1d5e63686486f5a81d884b6bc4d965426737b82888b","common_height":541,"follower_height":541,"transactions_checked":35} |
| Read chain summary | passed | — | — | — | — | — | — | — | "see chain summary" |

## Chain summary

```json
{
  "average_block_time_s": 0.2,
  "block_intervals_sampled": 100,
  "chain_id": 84538453,
  "latest_block": 541,
  "latest_timestamp_unix_s": 1796692440,
  "pq_transaction_blocks": [
    {
      "hash": "0xad7e71445fecd8d864c53f3e90122d596412857be42f47c66834ae04cf41b946",
      "number": 456,
      "size_bytes": 2701,
      "transaction_count": 3
    },
    {
      "hash": "0xad3345a37449a0f3d6f598404b4da98f63e88e9e80ccb7cf6d9630ddc94e4f4a",
      "number": 459,
      "size_bytes": 8911,
      "transaction_count": 3
    },
    {
      "hash": "0xbe88c9301828d03d67aaa7d21fa36a9bcc1abbb8a0c8fed573c544c13246c1ed",
      "number": 463,
      "size_bytes": 9027,
      "transaction_count": 3
    },
    {
      "hash": "0x8f31b7125e3707340dc693826cc4a115eb28045a184106d3330e1a19f088aacc",
      "number": 465,
      "size_bytes": 1337,
      "transaction_count": 3
    },
    {
      "hash": "0x5d8232f5b59cc70c6c6dc43e4f131adcbd379b83035327c83bac513dd7e9f10a",
      "number": 468,
      "size_bytes": 2767,
      "transaction_count": 3
    },
    {
      "hash": "0x30079f3f08d6ca2a2e794ddde37b35da78b35a252ae0b48d023e0d149df69bee",
      "number": 471,
      "size_bytes": 8976,
      "transaction_count": 3
    },
    {
      "hash": "0xfdd87b2bdad7214399139a8db65d1342d43168ca48ae57f3cefc1081f35d51c7",
      "number": 475,
      "size_bytes": 9092,
      "transaction_count": 3
    },
    {
      "hash": "0x28b38808f0069c6f9dfb2b9530682766320b513226e6bd6317b16c9db28b2bfd",
      "number": 477,
      "size_bytes": 1402,
      "transaction_count": 3
    },
    {
      "hash": "0x9d92719af7b194fb539dac7202ce4697cc1a13618161c2b12ca42b8b5705cc2b",
      "number": 489,
      "size_bytes": 3175,
      "transaction_count": 3
    },
    {
      "hash": "0xaf32062f842becc9e9e663978db7642055cfb5474d7a0004970cce3a090de227",
      "number": 497,
      "size_bytes": 9351,
      "transaction_count": 3
    },
    {
      "hash": "0x5aca0f9ef1c7d1772f42c788cc6476eac20081cbb1a52f73b78fefeb72b00174",
      "number": 503,
      "size_bytes": 2882,
      "transaction_count": 3
    },
    {
      "hash": "0xc1e860d912a801d392124e93d20e4b0b657d1f2e27bf3adf18048dac187e7032",
      "number": 505,
      "size_bytes": 3278,
      "transaction_count": 3
    },
    {
      "hash": "0x5a7f41de933b534697b90ddc80c63e08563c2f1232cd3a7b5112ea2dbf1816c9",
      "number": 508,
      "size_bytes": 2881,
      "transaction_count": 3
    },
    {
      "hash": "0xe5a27c8f71851578fb28925064806079b38129d2e95bedd3f576c4a1143990d5",
      "number": 513,
      "size_bytes": 9091,
      "transaction_count": 3
    },
    {
      "hash": "0x7a1200af8d0ad9337db6376ab8e44f940ed43e691dbc1f244fa6205109001ac9",
      "number": 517,
      "size_bytes": 9487,
      "transaction_count": 3
    },
    {
      "hash": "0xf1900a6757d44fdb1cda6827358c0762caffb3ee09053df2e80cf39154e2a32c",
      "number": 521,
      "size_bytes": 9091,
      "transaction_count": 3
    },
    {
      "hash": "0x60b1117820911c3bb653897ecc1f7cda060f81298b5266cf578f9db0b5b3dc54",
      "number": 527,
      "size_bytes": 10750,
      "transaction_count": 3
    },
    {
      "hash": "0x629b1018939f5bd9f5dbcf67aaf77a36ec1961f4c0218f2824816f3642df7a39",
      "number": 530,
      "size_bytes": 9385,
      "transaction_count": 3
    },
    {
      "hash": "0xd241f9400d8356e31c6b19b625adf58562210098b8676498651b41d521c8330d",
      "number": 533,
      "size_bytes": 3060,
      "transaction_count": 3
    },
    {
      "hash": "0x8b60de579e99ee326c20541af7c743c08ed042b7b4492105fd7c3aba853a8384",
      "number": 539,
      "size_bytes": 1316,
      "transaction_count": 3
    }
  ]
}
```

## Key registry, P-521 repricing (at `fd2643507e`)

The devnet was rebuilt at `fd2643507e` (Falcon-512 key registry; P-521 verified with `aws-lc-rs` and priced
at 40,000 gas) and the runner passed **69 of 69** steps. On Linux at `1853b2a25c` the workspace compile
check, the tests of every crate this work touches and the aggregator's locked build passed; at
`fd2643507e` the systems-test crate, the load tests and the CLI compile.

Registry steps:

| Step | Result | Gas used | Raw bytes |
|---|---|---|---|
| Signature-only transfer before registration | rejected by the pool | | 765 |
| Register the key, sent from the Falcon-512 account itself | success | 265,124 | 2,699 |
| Signature-only transfer | success | 40,496 | 765 |
| Full-form transfer, after registration | success | 52,148 | 1,662 |
| Register the same key again | success, entry unchanged | 265,124 | 2,699 |
| Signature-only named payer | success | 48,196 | 831 |

Registering again was billed the same 265,124 because Base bills the transaction's declared gas limit and
the runner declares the same limit both times; the precompile call itself costs 2,600 for a key that is
already registered (`eth_estimateGas` returns 59,094 for that call and 243,778 for a new key).

The playground's Send tab was then driven in headless Chrome against the same devnet: status "not
registered"; a first send, which used the full form (1,670 bytes, 76,576 gas to a new address); "Register
key" (success, 265,124 gas); status "registered"; a signature-only send (772 bytes, 64,924 gas to a new
address); a full-form send with the box checked (1,670 bytes); and registering again (success). The only
browser errors were a missing favicon and extension noise.
