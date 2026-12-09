# Base PQ devnet report

| Step | Status | Hash | Block | Block hash | Gas used | Raw bytes | Sender auth bytes | Payer auth bytes | Details |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Wait for PQ activation | passed | — | — | — | — | — | — | — | {"method":"eth_call","output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000201"} |
| Fund Falcon-512 | passed | 0xbef45417cc0aebccd11babc5ab4a9604b955cacffe23c90d3546f500fa025403 | 218 | 0xcce79fb3bfe1485c7f881e87ab6db109f555ffa72cd610a07b5c537e6a829d67 | 25200 | 120 | — | — | {"funded_address":"0x3e14f219aab65bfa29820bb6467d5364fa914f61","funded_wei":"0x16345785d8a0000"} |
| Fund leanSPHINCS | passed | 0x44c696404fefb85812b2de1046f8f016b6ee4959608d2d30d060791b964b10d1 | 221 | 0x2d4cb83308acf9827e91d0a0607282fed4fb7bcfbe67e7d95c2da372292fa5be | 25200 | 120 | — | — | {"funded_address":"0xad508cf479194c441695b8691bbe36ed4b126b2f","funded_wei":"0x16345785d8a0000"} |
| Fund SLH-DSA-SHA2-128s | passed | 0xdaf06950dfe826bb064c1cbefa4b174e803b4f7148d70c80368baee05d04424f | 223 | 0x8ff72052142624ba6b5b2465dbac372f31747549e4802d49f6c7235c707ed07f | 25200 | 120 | — | — | {"funded_address":"0xdae71cd1c5852477859a26c1a2bfe177377cea97","funded_wei":"0x16345785d8a0000"} |
| Fund P-521 (classical, not post-quantum) | passed | 0x7925aebf2e85e1253a1e68d5157a6dfebf9b7357510e30fe99ad6dde2cb3baa3 | 226 | 0xc57cb6171c7b80e5e718bbdc68632824bcf9b6ce99cd8f9e5c221c09bc55c15d | 25200 | 120 | — | — | {"funded_address":"0x24a440a29112d58228286f22164db52bb6c20405","funded_wei":"0x16345785d8a0000"} |
| Fund secp256k1 | passed | 0x787aae80e50b58c5d1051139b56c57fe60c1ff1c1b0b0f93c22a5ba8ab062c04 | 228 | 0x355f63328291a98e9f76f77bb588f5c44902ab9c97d4ce0ac45310d149def173 | 25200 | 120 | — | — | {"funded_address":"0x78bb5089f9a36a8fc5643ac53078b90c1dd50129","funded_wei":"0x16345785d8a0000"} |
| EIP-1559 baseline | passed | 0x5fc81212c5bb099855e4bb41f3c9329a172344879d76c9e6cb486ff7c35b66cc | 231 | 0xc4795222b6a2ae98563d22b05875c048f3ad821d785a1c33296d2e7679b08ab0 | 25200 | 112 | — | — | {"sender":"0x78bb5089f9a36a8fc5643ac53078b90c1dd50129"} |
| Bare secp256k1 Base baseline | passed | 0x5635f8e8468fa2c9ae61044950ed76fbc17d4c9514c7769941035c224ab72c6d | 233 | 0x2cc01b15f3fde62a84377a27ce2c11ab2d12e874c625ce432aa37f387ae4b1bc | 26820 | 122 | 65 | 0 | {"payer":null,"sender":"0x78bb5089f9a36a8fc5643ac53078b90c1dd50129"} |
| Falcon-512 transfer | passed | 0xeb9ca4acd926963f31fe233053633197a47001125fbbb4893fcae172da800e4b | 236 | 0x0c1a13207d36f4077eb2e22f79bae954a7de7f23fcd5958d48ad866ea68de10c | 52148 | 1662 | 1583 | 0 | {"payer":null,"sender":"0x3e14f219aab65bfa29820bb6467d5364fa914f61"} |
| leanSPHINCS transfer | passed | 0x49671d459beac47e4cbb12d3ff03e9d3ed8c5877aa0a16de2ae840efb921fbee | 239 | 0x20db98956fe51e178e87fe4c6a794e36e55aa73f2f247e38791c927359de78a8 | 165492 | 7872 | 7792 | 0 | {"payer":null,"sender":"0xad508cf479194c441695b8691bbe36ed4b126b2f"} |
| SLH-DSA-SHA2-128s transfer | passed | 0xdbb6b17c1ebc6a3b084a309b1752feefb5a1b6d0cb1b27f071458f3b1249d4f4 | 243 | 0xf5423c6cf7645e0c33b1efab0ed6d36fd918f251e43eb7e1691bac2f340ba168 | 325348 | 7988 | 7908 | 0 | {"payer":null,"sender":"0xdae71cd1c5852477859a26c1a2bfe177377cea97"} |
| P-521 (classical, not post-quantum) transfer | passed | 0x9e8f31adfc619922260e0f31c07f65997f8b7107a3bfcdafb990f75f487b2883 | 245 | 0x1370f807392ac500ee0094762a941c7298edcc8099e9d02f729d35d009300dc5 | 67324 | 298 | 219 | 0 | {"payer":null,"sender":"0x24a440a29112d58228286f22164db52bb6c20405"} |
| Falcon-512 named payer | passed | 0xd5051fc57791976c54cc97a300ba9d14876f21beeb42e53d663ab8c1eed1c7e6 | 248 | 0x9d336ef868cfc835716ad15ddb264d0161c1efbdc432f2c457ea4785a81bd7e7 | 59848 | 1728 | 65 | 1583 | {"payer":"0x3e14f219aab65bfa29820bb6467d5364fa914f61","sender":"0x78bb5089f9a36a8fc5643ac53078b90c1dd50129"} |
| leanSPHINCS named payer | passed | 0x72e0180e9862337d79f6e745f0a27ab0e4a927bb806292d63efeb42d012076b4 | 251 | 0x05511523534f9ba83a3919cef1e3da9754b97f719988e36091c55d8a2c27ca84 | 173192 | 7937 | 65 | 7792 | {"payer":"0xad508cf479194c441695b8691bbe36ed4b126b2f","sender":"0x78bb5089f9a36a8fc5643ac53078b90c1dd50129"} |
| SLH-DSA-SHA2-128s named payer | passed | 0x67f75d8516efe7bf27d4beecf86627c2faaaa8a5b7a301dd2a0f05e443032319 | 255 | 0x045bcbd739e0d697489d24762faf77d7fd194b978634474fb8c50d716f633721 | 333048 | 8053 | 65 | 7908 | {"payer":"0xdae71cd1c5852477859a26c1a2bfe177377cea97","sender":"0x78bb5089f9a36a8fc5643ac53078b90c1dd50129"} |
| P-521 (classical, not post-quantum) named payer | passed | 0x945ff52406272c985111597744f7c232623f466dc8383caaa042882559078432 | 257 | 0x32a1ec2c46b1fb2b63302a9c300afff96e8b2d505835558c50ecb467126b35d7 | 75024 | 363 | 65 | 219 | {"payer":"0x24a440a29112d58228286f22164db52bb6c20405","sender":"0x78bb5089f9a36a8fc5643ac53078b90c1dd50129"} |
| Falcon-512 corrupted signature rejected | passed | 0x51bcae018f61f3b5f39fb5bdde183922c6ebe908bfcd2042b94bd13aa56c1b89 | — | — | — | 1662 | 1583 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| leanSPHINCS corrupted signature rejected | passed | 0x6dc437d257df8e24e87129e71417b65964f154136ecf3b0333458f16f41af976 | — | — | — | 7872 | 7792 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| SLH-DSA-SHA2-128s corrupted signature rejected | passed | 0xe6fc9c10a015136ee4df43c5e0bd224c25b0f8fc15e5f0eef76dcba259116915 | — | — | — | 7988 | 7908 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| P-521 (classical, not post-quantum) corrupted signature rejected | passed | 0x22a25e5443da168a43bb82ff4549e31113848b1b8c4d4a027daac027205a3850 | — | — | — | 298 | 219 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signature recovery or verification failed"} |
| Falcon-512 verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":84244,"input_bytes":1595,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000201"} |
| Falcon-512 verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":84244,"input_bytes":1595,"output":"0x","precompile":"0x0000000000000000000000000000000000000201"} |
| leanSPHINCS verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":334794,"input_bytes":7804,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000202"} |
| leanSPHINCS verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":334794,"input_bytes":7804,"output":"0x","precompile":"0x0000000000000000000000000000000000000202"} |
| SLH-DSA-SHA2-128s verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":339622,"input_bytes":7920,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000203"} |
| SLH-DSA-SHA2-128s verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":339622,"input_bytes":7920,"output":"0x","precompile":"0x0000000000000000000000000000000000000203"} |
| P-521 (classical, not post-quantum) verify precompile (valid) | passed | — | — | — | — | — | — | — | {"gas_estimate":65126,"input_bytes":231,"output":"0x0000000000000000000000000000000000000000000000000000000000000001","precompile":"0x0000000000000000000000000000000000000205"} |
| P-521 (classical, not post-quantum) verify precompile (corrupted) | passed | — | — | — | — | — | — | — | {"gas_estimate":65114,"input_bytes":231,"output":"0x","precompile":"0x0000000000000000000000000000000000000205"} |
| Solidity deploy Falcon-512 | passed | 0x50a543f47e19046c3271a81a601183df6dc23e862605f6293580a12fbd661d25 | 263 | 0x1ce07b56019e9d21e090034df82670e2c6fa502a10cbb2d04e422d9df5dfd9cb | 946088 | 4249 | — | — | {"contract":"0x21aafc6c419dd1c09af0b444ef417234fdb9b169"} |
| Solidity fund Falcon-512 | passed | 0xa6b52a570d6729b56ec6f20a5cc2123b8d5586ea2e7c67ef4d6ca4a37ed2718a | 266 | 0x1f4c0c8bb7dca9d8add38e45ea5909c57eb058adaf3cf3110c22e480a7b157c1 | 25464 | 120 | — | — | {"funded_address":"0x21aafc6c419dd1c09af0b444ef417234fdb9b169","funded_wei":"0x16345785d8a0000"} |
| Solidity execute Falcon-512 | passed | 0x3be5a59f385dc6dc43ac4a829dc7b936257345eb761518e91a32885402b34fe9 | 269 | 0x8786ca024e6db335e8a6ceeb8208a76e098ec61c14dbb9fa6b1f10d4653d0d7c | 116271 | 2136 | — | — | {"contract":"0x21aafc6c419dd1c09af0b444ef417234fdb9b169"} |
| Solidity corrupted PQ signature reverts (Falcon-512) | passed | — | — | — | — | — | — | — | {"rpc_error":"eth_call: server returned an error response: error code 3: execution reverted, data: \"0xfedfa823\""} |
| Solidity deploy leanSPHINCS | passed | 0x24a91bc1359eb4a02cfcb805a7eeeffc608e522e665f9a6dab80c9ed144e589f | 271 | 0xfc8f01a6f7e2332078a37e7f8136b61fbbd3c8065388d4f38df018ba8260ec29 | 946119 | 4249 | — | — | {"contract":"0xb1533a014d2b939dea70abb3fa5ec156b4254ea6"} |
| Solidity fund leanSPHINCS | passed | 0x0598f205c0ad36c0b4fd7d2bf52798782e9a3b8d4e84db6ee81cac5e4b02d125 | 274 | 0x3a337313aa2597132e58c828325ca85ea8810fedde5d9d87fe23224a09b6eb58 | 25464 | 120 | — | — | {"funded_address":"0xb1533a014d2b939dea70abb3fa5ec156b4254ea6","funded_wei":"0x16345785d8a0000"} |
| Solidity execute leanSPHINCS | passed | 0x19e7de20f0dd0c15154c218dad7adff17777bea8df2f9a6074d3513c9988c949 | 277 | 0x842d0138ebc7de7e8b555a44a4dd6e1087eff57748313be112892b83667c2d03 | 409760 | 8312 | — | — | {"contract":"0xb1533a014d2b939dea70abb3fa5ec156b4254ea6"} |
| Solidity corrupted PQ signature reverts (leanSPHINCS) | passed | — | — | — | — | — | — | — | {"rpc_error":"eth_call: server returned an error response: error code 3: execution reverted, data: \"0xfedfa823\""} |
| Native fund Falcon-512 | passed | 0x15f7a7e12533ab6f6348f8d02b94e13d0731062972b7228c0b50c93de333912f | 280 | 0xf479c5c55c1b9b6b803d92e973be5d37c50fb83bb5028615413d505fc2c898e5 | 25200 | 120 | — | — | {"funded_address":"0xd437a19a5827e30c0ead1c7e56b52f93f62aa2d6","funded_wei":"0x16345785d8a0000"} |
| Native Falcon-512 config hash before first transfer | passed | — | — | — | — | — | — | — | {"account":"0xd437a19a5827e30c0ead1c7e56b52f93f62aa2d6","config_hash":"0x0000000000000000000000000000000000000000000000000000000000000000"} |
| Native Falcon-512 first transfer | passed | 0x60d098710d69d7f38db4fb73ccbbc7ca39bf91edcab8bb7cab33535347c92cfb | 282 | 0x8d83096204cb54a742ec2e53fead630d84f1f42216721aad2869acdee6e8784a | 80128 | 1843 | 1763 | 0 | {"payer":null,"sender":"0xd437a19a5827e30c0ead1c7e56b52f93f62aa2d6"} |
| Native Falcon-512 config hash after first transfer | passed | — | — | — | — | — | — | — | {"account":"0xd437a19a5827e30c0ead1c7e56b52f93f62aa2d6","config_hash":"0x218286ae7bcde5f3cdeaca9dd437a19a5827e30c0ead1c7e56b52f93f62aa2d6"} |
| Native Falcon-512 one signature rejected | passed | 0x4f4cb2ef5e3478128fdf04c2c08c2efa0caa115c0e0d53716bd0ccbcdd7077ae | — | — | — | 252 | 175 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| Native Falcon-512 updateConfig | passed | 0x9816dbac8772f1c539f0f81252737c30cee1c9826a40bd4337196a92520eb759 | 285 | 0xbf544ea5a57c8d05477e77d5c4192af3c29c105b1a908848d2d7157b2dfdfe72 | 126564 | 2239 | 1763 | 0 | {"payer":null,"sender":"0xd437a19a5827e30c0ead1c7e56b52f93f62aa2d6"} |
| Native Falcon-512 old config rejected | passed | 0x3728a48a1d972f706e85143efecbd64c0243e174c423aa0bd753494d88135fcb | — | — | — | 1843 | 1763 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: configuration does not match the stored configuration hash"} |
| Native Falcon-512 new owners accepted | passed | 0x3152e12b1e609548b56a46e9afb1ba5dad53ecc47bdf5ac152942f0c665a5612 | 287 | 0xfadd1e29a7839143ea3361a8e24fe0fc8dd4445e274c94d302bf89c490f4184c | 60128 | 1842 | 1763 | 0 | {"payer":null,"sender":"0xd437a19a5827e30c0ead1c7e56b52f93f62aa2d6"} |
| Native fund leanSPHINCS | passed | 0xf5b8671ee7c3d9c02c37c11a026b9f5f83404c0471c9ab6cf91a0457d4544082 | 290 | 0x71cc70eb5226353aa8cea1bdfabef4ced8dde419dbd2a97f5b507b4ee0c1aae5 | 25200 | 120 | — | — | {"funded_address":"0xf85c4e217b81ceaf736cb5cec8a13d56298ffae6","funded_wei":"0x16345785d8a0000"} |
| Native leanSPHINCS config hash before first transfer | passed | — | — | — | — | — | — | — | {"account":"0xf85c4e217b81ceaf736cb5cec8a13d56298ffae6","config_hash":"0x0000000000000000000000000000000000000000000000000000000000000000"} |
| Native leanSPHINCS first transfer | passed | 0xe918a4e49fa6df9592de3f2a602c0bb9114f07b9224e53c9c5a7a5c3a50ee2cd | 293 | 0x113f3635a987bd857163478c1a0687377b13b7c7b8bb4e669d35c03d64c2358c | 193472 | 8052 | 7972 | 0 | {"payer":null,"sender":"0xf85c4e217b81ceaf736cb5cec8a13d56298ffae6"} |
| Native leanSPHINCS config hash after first transfer | passed | — | — | — | — | — | — | — | {"account":"0xf85c4e217b81ceaf736cb5cec8a13d56298ffae6","config_hash":"0x462c91de9207b097e7360183f85c4e217b81ceaf736cb5cec8a13d56298ffae6"} |
| Native leanSPHINCS one signature rejected | passed | 0x1d6725a35128779a5258b6b4835a6b47b3f2bde8604a951379e069fa8649e6a5 | — | — | — | 252 | 175 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| Native leanSPHINCS updateConfig | passed | 0x634c22a8cd8041aa57ff9183cdaea96fab6388b5649f05e8eedcd4de6b0358f7 | 297 | 0xc4cd3604fed6ae000a19bd4028a5ad119d19f6f728b13e2fccfccea9dc442b46 | 239908 | 8448 | 7972 | 0 | {"payer":null,"sender":"0xf85c4e217b81ceaf736cb5cec8a13d56298ffae6"} |
| Native leanSPHINCS old config rejected | passed | 0x118f0fd7b0fa6db9cf3c74c2377d9d1d46a51f77528571f643f723c1874e8355 | — | — | — | 8052 | 7972 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: configuration does not match the stored configuration hash"} |
| Native leanSPHINCS new owners accepted | passed | 0xa602186a87966716a6e4324b387b95a1161571cb89ce611b6b7ea2db56b63f75 | 301 | 0xfb1264f8d04103614572def99a11908687c1ce89bc1165efef741bf5dca17ca5 | 173472 | 8052 | 7972 | 0 | {"payer":null,"sender":"0xf85c4e217b81ceaf736cb5cec8a13d56298ffae6"} |
| M-of-N 2-of-3 fund | passed | 0x5c6588f0b1b0325af424e8be16d2a98b4212530a76ff442f63cb8c630e986ae3 | 303 | 0x085047996527e279a6e7b05bba375580950a1521f5bf122f53c6d6c6051589d4 | 25200 | 120 | — | — | {"funded_address":"0x9d6134705b644a42dd6b5c5a838bc06d37381003","funded_wei":"0x16345785d8a0000"} |
| M-of-N 2-of-3 Falcon-512 + SLH-DSA-SHA2-128s accepted | passed | 0xd674fe192f6e619e48b692e81f4bfceb5df97169df36d6ba6c7c5cf35666eb5b | 307 | 0x6a998bbb9632b18233296e4f91a4c674433c1d41c7299431295ae68012457d5b | 378016 | 9711 | 9631 | 0 | {"payer":null,"sender":"0x9d6134705b644a42dd6b5c5a838bc06d37381003"} |
| M-of-N 2-of-3 SLH-DSA-SHA2-128s + P-521 (classical, not post-quantum) accepted | passed | 0xa09dabaeded7b0a213d17f141b95d8e3c6f4937c12c20503dfa8efac908fc89e | 311 | 0xe611c793eb275df4b62dd146f53b6b225a478427aed4c73ba9492d08e9319cc4 | 393176 | 8346 | 8266 | 0 | {"payer":null,"sender":"0x9d6134705b644a42dd6b5c5a838bc06d37381003"} |
| M-of-N 2-of-3 Falcon-512 + P-521 (classical, not post-quantum) accepted | passed | 0x7ec36292302df325814c4dbc78f2508e36d6de4b69a280c12f25c180a39f93ab | 313 | 0xf5302eb962aece9b93c42e2cef47d040b1d71e2212b601237e0babca864d6116 | 119976 | 2021 | 1941 | 0 | {"payer":null,"sender":"0x9d6134705b644a42dd6b5c5a838bc06d37381003"} |
| M-of-N 2-of-3 P-521 (classical, not post-quantum) alone rejected | passed | 0x880439b2458762eb3873c5b64285c1ddb2a8ff27035328bb5c2b5898294367b0 | — | — | — | 434 | 354 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: signer weights do not reach the threshold"} |
| M-of-N 2-of-3 all three rejected as non-minimal | passed | 0x8ff773b25d86d4f93a6aa370f674dcc25519c3b814d5e1480138a457e5672793 | — | — | — | 9932 | 9852 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: superfluous signature: the threshold is met without one signer"} |
| M-of-N weighted 2,1,1 fund | passed | 0xc6703741dee458f4efc0ee5bf3fa49b2fe6a98ca8a764df4d5e824ede3293c00 | 318 | 0x923f08030106b6ab436f358f27d3936a78e7fce28494ca6b7d5d03ec25813877 | 25200 | 120 | — | — | {"funded_address":"0x6a7562f38df58549c7e0f5c7fb801aa875b4ac22","funded_wei":"0x16345785d8a0000"} |
| M-of-N weighted heavy owner alone accepted | passed | 0x8256712590dbecd1632e53aba43a880f945baa363e838592bb4398243eeab49f | 320 | 0xc7bf77256afcb260c2a9686e07c335064dc8e1577f8b8fa9b27d29f6d3f563e4 | 52104 | 277 | 199 | 0 | {"payer":null,"sender":"0x6a7562f38df58549c7e0f5c7fb801aa875b4ac22"} |
| M-of-N weighted heavy + light rejected as non-minimal | passed | 0xe6a6730cb130868654b83c604c4abaf34c0d0bc74edce2548d721c0c5211caaf | — | — | — | 1867 | 1787 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: superfluous signature: the threshold is met without one signer"} |
| Registry: Falcon-512 signature-only rejected before registration | passed | 0x4c4de8bcf68b5369b95783ca3acbf29af66e78cbcaf22b1229a1fe0fe2f1f315 | — | — | — | 765 | 686 | 0 | {"rpc_error":"eth_sendRawTransaction: server returned an error response: error code -32000: Base transaction validation failed: no public key is registered for the account"} |
| Registry: register the Falcon-512 key | passed | 0x69b394fc90a43ec267da82bfebac7d4f7800cdf1f8c0e03aef9bda6b2215a52e | 323 | 0xa1bdca045ebed4a19b79e6ccfe4935b22d462c4ca032bd308c65491168ae01d7 | 265172 | 2699 | 1583 | 0 | {"account":"0x3e14f219aab65bfa29820bb6467d5364fa914f61","gas_used":265172,"registered_key_bytes":897} |
| Registry: Falcon-512 signature-only transfer | passed | 0xab2a550e8c58a256070a4f7bcdbafa2068072d5a7558f343f34084616ed64c18 | 325 | 0x425b73b2c92d7cd6e5cd0fc835e96b2d75ace21bf84a1667694304f71d22d16d | 40496 | 765 | 686 | 0 | {"full_form_raw_bytes":1662,"raw_bytes":765,"sender":"0x3e14f219aab65bfa29820bb6467d5364fa914f61"} |
| Registry: Falcon-512 full form still accepted | passed | 0x975c2b085d7847cd56d11b425b17d7f5208f10bc650413d7a4cbc23578b27c71 | 328 | 0x19337923b765efad8664f0bd92233fa95b7e5af1543f50b29482524b89463b57 | 52148 | 1662 | 1583 | 0 | {"payer":null,"sender":"0x3e14f219aab65bfa29820bb6467d5364fa914f61"} |
| Registry: registering again changes nothing | passed | 0xb7000e21d4a192beea317d0da5f8e05f08f130f61a751efb9a51f4d9948674de | 330 | 0x22b4c93685c85898636cab56f8271e2fc5a7c9a2be2ed2c5ffb4016b076db085 | 265172 | 2699 | 1583 | 0 | {"account":"0x3e14f219aab65bfa29820bb6467d5364fa914f61","gas_used":265172} |
| Registry: Falcon-512 signature-only named payer | passed | 0xf2f3f030fa133e01b22a4b774d126038886d95c22e101c5a6afa1fc4956fba6e | 333 | 0x9c0cb4df6c286cfca88f1b73d9937dd8208bc4833009c63092c99b49eaa23cd0 | 48196 | 831 | 65 | 686 | {"payer":"0x3e14f219aab65bfa29820bb6467d5364fa914f61","sender":"0x78bb5089f9a36a8fc5643ac53078b90c1dd50129"} |
| Follower converges and exposes included transactions | passed | — | — | — | — | — | — | — | {"builder_height":334,"common_block_hash":"0xb307cd6778953d53190e6f4f672b2d735d8898b212c7c4695719c32a567bc065","common_height":334,"follower_height":334,"transactions_checked":40} |
| Read chain summary | passed | — | — | — | — | — | — | — | "see chain summary" |

## Chain summary

```json
{
  "average_block_time_s": 0.2,
  "block_intervals_sampled": 100,
  "chain_id": 84538453,
  "latest_block": 334,
  "latest_timestamp_unix_s": 1796778686,
  "pq_transaction_blocks": [
    {
      "hash": "0x0c1a13207d36f4077eb2e22f79bae954a7de7f23fcd5958d48ad866ea68de10c",
      "number": 236,
      "size_bytes": 2700,
      "transaction_count": 3
    },
    {
      "hash": "0x20db98956fe51e178e87fe4c6a794e36e55aa73f2f247e38791c927359de78a8",
      "number": 239,
      "size_bytes": 8910,
      "transaction_count": 3
    },
    {
      "hash": "0xf5423c6cf7645e0c33b1efab0ed6d36fd918f251e43eb7e1691bac2f340ba168",
      "number": 243,
      "size_bytes": 9026,
      "transaction_count": 3
    },
    {
      "hash": "0x1370f807392ac500ee0094762a941c7298edcc8099e9d02f729d35d009300dc5",
      "number": 245,
      "size_bytes": 1336,
      "transaction_count": 3
    },
    {
      "hash": "0x9d336ef868cfc835716ad15ddb264d0161c1efbdc432f2c457ea4785a81bd7e7",
      "number": 248,
      "size_bytes": 2766,
      "transaction_count": 3
    },
    {
      "hash": "0x05511523534f9ba83a3919cef1e3da9754b97f719988e36091c55d8a2c27ca84",
      "number": 251,
      "size_bytes": 8975,
      "transaction_count": 3
    },
    {
      "hash": "0x045bcbd739e0d697489d24762faf77d7fd194b978634474fb8c50d716f633721",
      "number": 255,
      "size_bytes": 9091,
      "transaction_count": 3
    },
    {
      "hash": "0x32a1ec2c46b1fb2b63302a9c300afff96e8b2d505835558c50ecb467126b35d7",
      "number": 257,
      "size_bytes": 1402,
      "transaction_count": 3
    },
    {
      "hash": "0x8786ca024e6db335e8a6ceeb8208a76e098ec61c14dbb9fa6b1f10d4653d0d7c",
      "number": 269,
      "size_bytes": 3175,
      "transaction_count": 3
    },
    {
      "hash": "0x842d0138ebc7de7e8b555a44a4dd6e1087eff57748313be112892b83667c2d03",
      "number": 277,
      "size_bytes": 9351,
      "transaction_count": 3
    },
    {
      "hash": "0x8d83096204cb54a742ec2e53fead630d84f1f42216721aad2869acdee6e8784a",
      "number": 282,
      "size_bytes": 2882,
      "transaction_count": 3
    },
    {
      "hash": "0xbf544ea5a57c8d05477e77d5c4192af3c29c105b1a908848d2d7157b2dfdfe72",
      "number": 285,
      "size_bytes": 3278,
      "transaction_count": 3
    },
    {
      "hash": "0xfadd1e29a7839143ea3361a8e24fe0fc8dd4445e274c94d302bf89c490f4184c",
      "number": 287,
      "size_bytes": 2881,
      "transaction_count": 3
    },
    {
      "hash": "0x113f3635a987bd857163478c1a0687377b13b7c7b8bb4e669d35c03d64c2358c",
      "number": 293,
      "size_bytes": 9091,
      "transaction_count": 3
    },
    {
      "hash": "0xc4cd3604fed6ae000a19bd4028a5ad119d19f6f728b13e2fccfccea9dc442b46",
      "number": 297,
      "size_bytes": 9487,
      "transaction_count": 3
    },
    {
      "hash": "0xfb1264f8d04103614572def99a11908687c1ce89bc1165efef741bf5dca17ca5",
      "number": 301,
      "size_bytes": 9091,
      "transaction_count": 3
    },
    {
      "hash": "0x6a998bbb9632b18233296e4f91a4c674433c1d41c7299431295ae68012457d5b",
      "number": 307,
      "size_bytes": 10750,
      "transaction_count": 3
    },
    {
      "hash": "0xe611c793eb275df4b62dd146f53b6b225a478427aed4c73ba9492d08e9319cc4",
      "number": 311,
      "size_bytes": 9385,
      "transaction_count": 3
    },
    {
      "hash": "0xf5302eb962aece9b93c42e2cef47d040b1d71e2212b601237e0babca864d6116",
      "number": 313,
      "size_bytes": 3060,
      "transaction_count": 3
    },
    {
      "hash": "0xc7bf77256afcb260c2a9686e07c335064dc8e1577f8b8fa9b27d29f6d3f563e4",
      "number": 320,
      "size_bytes": 1316,
      "transaction_count": 3
    },
    {
      "hash": "0xa1bdca045ebed4a19b79e6ccfe4935b22d462c4ca032bd308c65491168ae01d7",
      "number": 323,
      "size_bytes": 3738,
      "transaction_count": 3
    },
    {
      "hash": "0x425b73b2c92d7cd6e5cd0fc835e96b2d75ace21bf84a1667694304f71d22d16d",
      "number": 325,
      "size_bytes": 1804,
      "transaction_count": 3
    },
    {
      "hash": "0x19337923b765efad8664f0bd92233fa95b7e5af1543f50b29482524b89463b57",
      "number": 328,
      "size_bytes": 2701,
      "transaction_count": 3
    },
    {
      "hash": "0x22b4c93685c85898636cab56f8271e2fc5a7c9a2be2ed2c5ffb4016b076db085",
      "number": 330,
      "size_bytes": 3738,
      "transaction_count": 3
    },
    {
      "hash": "0x9c0cb4df6c286cfca88f1b73d9937dd8208bc4833009c63092c99b49eaa23cd0",
      "number": 333,
      "size_bytes": 1870,
      "transaction_count": 3
    }
  ]
}
```
