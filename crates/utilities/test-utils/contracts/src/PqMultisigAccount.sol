// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

/// @notice A relayable 2-of-2 account requiring one secp256k1 and one PQ signature.
contract PqMultisigAccount {
    address public immutable K1_OWNER;
    address public immutable PQ_VERIFIER;
    address public immutable PQ_OWNER;
    uint256 public nonce;

    error InvalidConfiguration();
    error InvalidK1Signature();
    error InvalidPqSignature();
    error CallFailed(bytes reason);

    constructor(address k1Owner_, address pqVerifier_, address pqOwner_) {
        if (
            k1Owner_ == address(0) || pqOwner_ == address(0)
                || (pqVerifier_ != address(0x0201) && pqVerifier_ != address(0x0202))
        ) revert InvalidConfiguration();
        K1_OWNER = k1Owner_;
        PQ_VERIFIER = pqVerifier_;
        PQ_OWNER = pqOwner_;
    }

    receive() external payable {}

    function execute(
        address to,
        uint256 value,
        bytes calldata data,
        bytes calldata k1Signature,
        bytes calldata pqPublicKey,
        bytes calldata pqSignature
    ) external returns (bytes memory) {
        bytes32 digest = keccak256(abi.encode(block.chainid, address(this), nonce, to, value, keccak256(data)));
        _checkK1(digest, k1Signature);
        _checkPq(digest, pqPublicKey, pqSignature);

        ++nonce;
        (bool ok, bytes memory result) = to.call{value: value}(data);
        if (!ok) revert CallFailed(result);
        return result;
    }

    function _checkK1(bytes32 digest, bytes calldata signature) private view {
        if (signature.length != 65) revert InvalidK1Signature();
        bytes32 r = bytes32(signature[0:32]);
        bytes32 s = bytes32(signature[32:64]);
        uint8 v = uint8(signature[64]);
        if (ecrecover(digest, v, r, s) != K1_OWNER) revert InvalidK1Signature();
    }

    function _checkPq(bytes32 digest, bytes calldata publicKey, bytes calldata signature) private view {
        if (address(uint160(uint256(keccak256(abi.encodePacked(PQ_VERIFIER, publicKey))))) != PQ_OWNER) {
            revert InvalidPqSignature();
        }
        (bool ok, bytes memory result) = PQ_VERIFIER.staticcall(abi.encodePacked(digest, publicKey, signature));
        if (!ok || result.length != 32 || abi.decode(result, (uint256)) != 1) revert InvalidPqSignature();
    }
}
