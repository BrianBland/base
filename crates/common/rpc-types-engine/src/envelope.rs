//! Execution payload envelope in network format and related types.
//!
//! This module uses the `snappy` compression algorithm to decompress the payload.
//! The license for snappy can be found in the `SNAPPY-LICENSE` at the root of the repository.

use alloc::vec::Vec;

use alloy_consensus::{Block, BlockHeader, Sealable, Transaction};
use alloy_eips::{Encodable2718, eip4895::Withdrawal, eip7685::Requests};
#[cfg(feature = "std")]
use alloy_primitives::Signature;
use alloy_primitives::{B256, Bytes, keccak256};
use alloy_rpc_types_engine::{
    CancunPayloadFields, ExecutionPayloadInputV2, ExecutionPayloadV3, PraguePayloadFields,
};

use crate::{
    BaseExecutionPayload, BaseExecutionPayloadSidecar, BaseExecutionPayloadV4, BlockSignature,
};
#[cfg(feature = "std")]
use crate::{BoundedExecutionPayloadV1, BoundedExecutionPayloadV2, BoundedExecutionPayloadV3};

/// Maximum allowed decoded size for a snappy-compressed [`NetworkPayloadEnvelope`].
///
/// Mirrors `MAX_GOSSIP_SIZE` in `base-consensus-gossip` and bounds the heap
/// allocation performed by [`NetworkPayloadEnvelope::decode_v1`] and friends.
/// Without this cap, a wire-valid 9 `MiB` snappy frame can declare a 200 `MiB`
/// decoded length and force the decoder to allocate that buffer before any
/// downstream length, SSZ, or signature check runs.
pub const MAX_DECOMPRESSED_ENVELOPE_BYTES: usize = 10 * (1 << 20);

/// A thin wrapper around [`BaseExecutionPayload`] that includes the parent beacon block root.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct BaseExecutionPayloadEnvelope {
    /// The parent beacon block root, if any.
    pub parent_beacon_block_root: Option<B256>,
    /// The execution payload.
    pub execution_payload: BaseExecutionPayload,
}

impl BaseExecutionPayloadEnvelope {
    /// Returns the payload hash over the ssz encoded payload envelope data.
    ///
    /// <https://specs.base.org/protocol/consensus/p2p#block-signatures>
    #[cfg(feature = "std")]
    pub fn payload_hash(&self) -> crate::PayloadHash {
        use ssz::Encode;
        let ssz_bytes = self.as_ssz_bytes();
        crate::PayloadHash::from(ssz_bytes.as_slice())
    }
}

#[cfg(feature = "std")]
impl ssz::Encode for BaseExecutionPayloadEnvelope {
    fn is_ssz_fixed_len() -> bool {
        false
    }

    fn ssz_append(&self, buf: &mut Vec<u8>) {
        // Write parent beacon block root only if the payload is not a v1 or v2 payload.
        // <https://specs.base.org/protocol/consensus/p2p#block-encoding>
        if !matches!(
            self.execution_payload,
            BaseExecutionPayload::V1(_) | BaseExecutionPayload::V2(_)
        ) {
            buf.extend_from_slice(self.parent_beacon_block_root.unwrap_or_default().as_slice());
        }

        // Write payload
        self.execution_payload.ssz_append(buf);
    }

    fn ssz_bytes_len(&self) -> usize {
        let mut len = 0;
        len += B256::ssz_fixed_len(); // parent_beacon_block_root is always 32 bytes
        len += self.execution_payload.ssz_bytes_len();
        len
    }
}

#[cfg(feature = "std")]
impl ssz::Decode for BaseExecutionPayloadEnvelope {
    fn is_ssz_fixed_len() -> bool {
        false
    }

    fn from_ssz_bytes(bytes: &[u8]) -> Result<Self, ssz::DecodeError> {
        if bytes.len() < B256::ssz_fixed_len() {
            return Err(ssz::DecodeError::InvalidByteLength {
                len: bytes.len(),
                expected: B256::ssz_fixed_len(),
            });
        }

        // Decode parent_beacon_block_root
        let parent_beacon_block_root = {
            let root_bytes = &bytes[..B256::ssz_fixed_len()];
            if root_bytes.iter().all(|&b| b == 0) {
                None
            } else {
                Some(B256::from_slice(root_bytes))
            }
        };

        // Decode payload
        let execution_payload =
            BaseExecutionPayload::from_ssz_bytes(&bytes[B256::ssz_fixed_len()..])?;

        Ok(Self { parent_beacon_block_root, execution_payload })
    }
}

impl From<NetworkPayloadEnvelope> for BaseExecutionPayloadEnvelope {
    fn from(envelope: NetworkPayloadEnvelope) -> Self {
        Self {
            execution_payload: envelope.payload,
            parent_beacon_block_root: envelope.parent_beacon_block_root,
        }
    }
}

/// Struct aggregating [`BaseExecutionPayload`] and [`BaseExecutionPayloadSidecar`] and encapsulating
/// complete payload supplied for execution.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ExecutionData {
    /// Execution payload.
    pub payload: BaseExecutionPayload,
    /// Additional fork-specific fields.
    pub sidecar: BaseExecutionPayloadSidecar,
    /// Optional Amsterdam block access list RLP bytes.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub block_access_list: Option<Bytes>,
}

impl ExecutionData {
    /// Creates new instance of [`ExecutionData`].
    pub const fn new(
        payload: BaseExecutionPayload,
        sidecar: BaseExecutionPayloadSidecar,
        block_access_list: Option<Bytes>,
    ) -> Self {
        Self { payload, sidecar, block_access_list }
    }

    /// Conversion from [`alloy_consensus::Block`]. Also returns the [`BaseExecutionPayloadSidecar`]
    /// extracted from the block.
    ///
    /// See also [`from_block_unchecked`](BaseExecutionPayload::from_block_slow).
    ///
    /// Note: This re-calculates the block hash.
    pub fn from_block_slow<T, H>(block: &Block<T, H>) -> Self
    where
        T: Encodable2718 + Transaction,
        H: BlockHeader + Sealable,
    {
        let (payload, sidecar) = BaseExecutionPayload::from_block_slow(block);

        Self::new(payload, sidecar, None)
    }

    /// Conversion from [`alloy_consensus::Block`]. Also returns the [`BaseExecutionPayloadSidecar`]
    /// extracted from the block.
    ///
    /// See also [`BaseExecutionPayload::from_block_unchecked`].
    pub fn from_block_unchecked<T, H>(block_hash: B256, block: &Block<T, H>) -> Self
    where
        T: Encodable2718 + Transaction,
        H: BlockHeader,
    {
        Self::from_block_unchecked_with_extras(block_hash, block, None)
    }

    /// Conversion from [`alloy_consensus::Block`] with optional Amsterdam block access list RLP
    /// bytes.
    pub fn from_block_unchecked_with_extras<T, H>(
        block_hash: B256,
        block: &Block<T, H>,
        block_access_list: Option<Bytes>,
    ) -> Self
    where
        T: Encodable2718 + Transaction,
        H: BlockHeader,
    {
        let (payload, sidecar) = BaseExecutionPayload::from_block_unchecked(block_hash, block);

        Self::new(payload, sidecar, block_access_list)
    }

    /// Creates a new instance from args to engine API method `newPayloadV2`.
    ///
    /// Spec: <https://specs.base.org/protocol/execution#engine_newpayloadv2>
    pub fn v2(payload: ExecutionPayloadInputV2) -> Self {
        Self::new(BaseExecutionPayload::v2(payload), BaseExecutionPayloadSidecar::default(), None)
    }

    /// Creates a new instance from args to engine API method `newPayloadV3`.
    ///
    /// Spec: <https://specs.base.org/protocol/execution#engine_newpayloadv3>
    pub fn v3(
        payload: ExecutionPayloadV3,
        versioned_hashes: Vec<B256>,
        parent_beacon_block_root: B256,
    ) -> Self {
        Self::new(
            BaseExecutionPayload::v3(payload),
            BaseExecutionPayloadSidecar::v3(CancunPayloadFields::new(
                parent_beacon_block_root,
                versioned_hashes,
            )),
            None,
        )
    }

    /// Creates a new instance from args to engine API method `newPayloadV4`.
    ///
    /// Spec: <https://specs.base.org/protocol/execution#engine_newpayloadv4>
    pub fn v4(
        payload: BaseExecutionPayloadV4,
        versioned_hashes: Vec<B256>,
        parent_beacon_block_root: B256,
        execution_requests: Requests,
    ) -> Self {
        Self::new(
            BaseExecutionPayload::v4(payload),
            BaseExecutionPayloadSidecar::v4(
                CancunPayloadFields::new(parent_beacon_block_root, versioned_hashes),
                PraguePayloadFields::new(execution_requests),
            ),
            None,
        )
    }

    /// Returns the parent beacon block root, if any.
    pub fn parent_beacon_block_root(&self) -> Option<B256> {
        self.sidecar.parent_beacon_block_root()
    }

    /// Return the withdrawals for the payload or attributes.
    pub const fn withdrawals(&self) -> Option<&Vec<Withdrawal>> {
        match &self.payload {
            BaseExecutionPayload::V1(_) => None,
            BaseExecutionPayload::V2(execution_payload_v2) => {
                Some(&execution_payload_v2.withdrawals)
            }
            BaseExecutionPayload::V3(execution_payload_v3) => {
                Some(execution_payload_v3.withdrawals())
            }
            BaseExecutionPayload::V4(base_execution_payload_v4) => {
                Some(base_execution_payload_v4.payload_inner.withdrawals())
            }
        }
    }

    /// Returns the parent hash of the block.
    pub const fn parent_hash(&self) -> B256 {
        self.payload.parent_hash()
    }

    /// Returns the hash of the block.
    pub const fn block_hash(&self) -> B256 {
        self.payload.block_hash()
    }

    /// Returns the number of the block.
    pub const fn block_number(&self) -> u64 {
        self.payload.block_number()
    }
}

/// Execution payload envelope in network format.
///
/// This struct is used to represent payloads that are sent over the
/// CL p2p network in a snappy-compressed format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkPayloadEnvelope {
    /// The execution payload.
    pub payload: BaseExecutionPayload,
    /// The sequencer's signature over the payload.
    pub signature: BlockSignature,
    /// The hash of the payload.
    pub payload_hash: PayloadHash,
    /// The parent beacon block root.
    pub parent_beacon_block_root: Option<B256>,
}

impl NetworkPayloadEnvelope {
    /// Snappy-decompresses `data` after checking that the declared decoded size
    /// does not exceed [`MAX_DECOMPRESSED_ENVELOPE_BYTES`].
    ///
    /// `snap::raw::decompress_len` parses only the varu32 preamble and never
    /// allocates, so this guard runs in O(1) and prevents an unauthenticated
    /// peer from forcing arbitrarily large heap allocations on the consensus
    /// node before any signature or SSZ check has run.
    #[cfg(feature = "std")]
    fn decompress_bounded(data: &[u8]) -> Result<Vec<u8>, PayloadEnvelopeError> {
        let declared = snap::raw::decompress_len(data)?;
        if declared > MAX_DECOMPRESSED_ENVELOPE_BYTES {
            return Err(PayloadEnvelopeError::DecodedTooLarge {
                given: declared,
                max: MAX_DECOMPRESSED_ENVELOPE_BYTES,
            });
        }
        Ok(snap::raw::Decoder::new().decompress_vec(data)?)
    }

    /// Decode a payload envelope from a snappy-compressed byte array.
    /// The payload version decoded is `ExecutionPayloadV1` from SSZ bytes.
    #[cfg(feature = "std")]
    pub fn decode_v1(data: &[u8]) -> Result<Self, PayloadEnvelopeError> {
        use ssz::Decode;
        let decompressed = Self::decompress_bounded(data)?;

        if decompressed.len() < 66 {
            return Err(PayloadEnvelopeError::InvalidLength);
        }

        let sig_data = &decompressed[..65];
        let block_data = &decompressed[65..];

        let signature = Signature::try_from(sig_data)?;
        let hash = PayloadHash::from(block_data);

        let payload =
            BaseExecutionPayload::V1(BoundedExecutionPayloadV1::from_ssz_bytes(block_data)?.0);

        Ok(Self {
            payload,
            signature: signature.into(),
            payload_hash: hash,
            parent_beacon_block_root: None,
        })
    }

    /// Encodes a payload envelope as a snappy-compressed byte array.
    #[cfg(feature = "std")]
    pub fn encode_v1(&self) -> Result<Vec<u8>, PayloadEnvelopeEncodeError> {
        use ssz::Encode;
        let execution_payload_v1 = match &self.payload {
            BaseExecutionPayload::V1(execution_payload_v1) => execution_payload_v1,
            _ => return Err(PayloadEnvelopeEncodeError::WrongVersion),
        };

        let mut data = Vec::new();
        data.extend_from_slice(&self.signature.secp256k1_bytes()?);
        let block_data = execution_payload_v1.as_ssz_bytes();
        data.extend_from_slice(block_data.as_slice());

        Ok(snap::raw::Encoder::new().compress_vec(&data)?)
    }

    /// Decode a payload envelope from a snappy-compressed byte array.
    /// The payload version decoded is `ExecutionPayloadV2` from SSZ bytes.
    #[cfg(feature = "std")]
    pub fn decode_v2(data: &[u8]) -> Result<Self, PayloadEnvelopeError> {
        use ssz::Decode;
        let decompressed = Self::decompress_bounded(data)?;

        if decompressed.len() < 66 {
            return Err(PayloadEnvelopeError::InvalidLength);
        }

        let sig_data = &decompressed[..65];
        let block_data = &decompressed[65..];

        let signature = Signature::try_from(sig_data)?;
        let hash = PayloadHash::from(block_data);

        let payload =
            BaseExecutionPayload::V2(BoundedExecutionPayloadV2::from_ssz_bytes(block_data)?.0);

        Ok(Self {
            payload,
            signature: signature.into(),
            payload_hash: hash,
            parent_beacon_block_root: None,
        })
    }

    /// Encodes a payload envelope as a snappy-compressed byte array.
    #[cfg(feature = "std")]
    pub fn encode_v2(&self) -> Result<Vec<u8>, PayloadEnvelopeEncodeError> {
        use ssz::Encode;
        let execution_payload_v2 = match &self.payload {
            BaseExecutionPayload::V2(execution_payload_v2) => execution_payload_v2,
            _ => return Err(PayloadEnvelopeEncodeError::WrongVersion),
        };

        let mut data = Vec::new();
        data.extend_from_slice(&self.signature.secp256k1_bytes()?);
        let block_data = execution_payload_v2.as_ssz_bytes();
        data.extend_from_slice(block_data.as_slice());

        Ok(snap::raw::Encoder::new().compress_vec(&data)?)
    }

    /// Decode a payload envelope from a snappy-compressed byte array.
    /// The payload version decoded is `ExecutionPayloadV3` from SSZ bytes.
    #[cfg(feature = "std")]
    pub fn decode_v3(data: &[u8]) -> Result<Self, PayloadEnvelopeError> {
        use ssz::Decode;
        let decompressed = Self::decompress_bounded(data)?;

        if decompressed.len() < 98 {
            return Err(PayloadEnvelopeError::InvalidLength);
        }

        let sig_data = &decompressed[..65];
        let parent_beacon_block_root = &decompressed[65..97];
        let block_data = &decompressed[97..];

        let signature = Signature::try_from(sig_data)?;
        let parent_beacon_block_root = B256::from_slice(parent_beacon_block_root);
        let hash = PayloadHash::from(
            [parent_beacon_block_root.as_slice(), block_data].concat().as_slice(),
        );

        let payload =
            BaseExecutionPayload::V3(BoundedExecutionPayloadV3::from_ssz_bytes(block_data)?.0);

        Ok(Self {
            payload,
            signature: signature.into(),
            payload_hash: hash,
            parent_beacon_block_root: Some(parent_beacon_block_root),
        })
    }

    /// Encodes a payload envelope as a snappy-compressed byte array.
    #[cfg(feature = "std")]
    pub fn encode_v3(&self) -> Result<Vec<u8>, PayloadEnvelopeEncodeError> {
        use ssz::Encode;
        let execution_payload_v3 = match &self.payload {
            BaseExecutionPayload::V3(execution_payload_v3) => execution_payload_v3,
            _ => return Err(PayloadEnvelopeEncodeError::WrongVersion),
        };

        let mut data = Vec::new();
        data.extend_from_slice(&self.signature.secp256k1_bytes()?);
        let parent_beacon_block_root =
            self.parent_beacon_block_root.ok_or(PayloadEnvelopeEncodeError::MissingData)?;
        data.extend_from_slice(parent_beacon_block_root.as_slice());
        let block_data = execution_payload_v3.as_ssz_bytes();
        data.extend_from_slice(block_data.as_slice());

        Ok(snap::raw::Encoder::new().compress_vec(&data)?)
    }

    /// Decode a payload envelope from a snappy-compressed byte array.
    /// The payload version decoded is `ExecutionPayloadV4` from SSZ bytes.
    #[cfg(feature = "std")]
    pub fn decode_v4(data: &[u8]) -> Result<Self, PayloadEnvelopeError> {
        let decompressed = Self::decompress_bounded(data)?;

        if decompressed.len() < 98 {
            return Err(PayloadEnvelopeError::InvalidLength);
        }

        let signature = Signature::try_from(&decompressed[..65])?;
        Self::decode_v4_body(signature.into(), &decompressed[65..])
    }

    /// Encodes a payload envelope as a snappy-compressed byte array.
    #[cfg(feature = "std")]
    pub fn encode_v4(&self) -> Result<Vec<u8>, PayloadEnvelopeEncodeError> {
        let mut data = Vec::new();
        data.extend_from_slice(&self.signature.secp256k1_bytes()?);
        self.encode_v4_body(data)
    }

    /// Decode a payload envelope from a snappy-compressed byte array.
    ///
    /// Version v5 is the post-quantum block signing topic: the v4 payload behind a tagged
    /// [`BlockSignature`] instead of a fixed 65-byte secp256k1 signature. The signature prefix is
    /// validated before the payload is decoded, and an epoch signature whose certificate does not
    /// cover the payload's timestamp is rejected before the payload is hashed.
    #[cfg(feature = "std")]
    pub fn decode_v5(data: &[u8]) -> Result<Self, PayloadEnvelopeError> {
        let decompressed = Self::decompress_bounded(data)?;
        let (signature, rest) = BlockSignature::decode_tagged(&decompressed)?;
        Self::decode_v4_body(signature, rest)
    }

    /// Encodes a payload envelope as a snappy-compressed byte array, see [`Self::decode_v5`].
    #[cfg(feature = "std")]
    pub fn encode_v5(&self) -> Result<Vec<u8>, PayloadEnvelopeEncodeError> {
        let mut data = Vec::new();
        self.signature.encode_tagged(&mut data)?;
        self.encode_v4_body(data)
    }

    /// Decodes `parent_beacon_block_root(32) || ssz(ExecutionPayloadV4)`, the part of the v4 and v5
    /// envelopes after the signature.
    #[cfg(feature = "std")]
    fn decode_v4_body(
        signature: BlockSignature,
        body: &[u8],
    ) -> Result<Self, PayloadEnvelopeError> {
        use ssz::Decode;

        if body.len() < 33 {
            return Err(PayloadEnvelopeError::InvalidLength);
        }

        let parent_beacon_block_root = B256::from_slice(&body[..32]);
        let block_data = &body[32..];
        let payload = BaseExecutionPayload::V4(BaseExecutionPayloadV4::from_ssz_bytes(block_data)?);
        if let BlockSignature::Epoch(epoch) = &signature
            && !epoch.certificate.covers(payload.timestamp())
        {
            return Err(PayloadEnvelopeError::EpochOutOfBounds);
        }
        let hash = PayloadHash::from(body);

        Ok(Self {
            payload,
            signature,
            payload_hash: hash,
            parent_beacon_block_root: Some(parent_beacon_block_root),
        })
    }

    /// Appends `parent_beacon_block_root(32) || ssz(ExecutionPayloadV4)` to the encoded signature
    /// in `data` and compresses the result.
    #[cfg(feature = "std")]
    fn encode_v4_body(&self, mut data: Vec<u8>) -> Result<Vec<u8>, PayloadEnvelopeEncodeError> {
        use ssz::Encode;
        let execution_payload_v4 = match &self.payload {
            BaseExecutionPayload::V4(execution_payload_v4) => execution_payload_v4,
            _ => return Err(PayloadEnvelopeEncodeError::WrongVersion),
        };

        let parent_beacon_block_root =
            self.parent_beacon_block_root.ok_or(PayloadEnvelopeEncodeError::MissingData)?;
        data.extend_from_slice(parent_beacon_block_root.as_slice());
        data.extend_from_slice(execution_payload_v4.as_ssz_bytes().as_slice());

        Ok(snap::raw::Encoder::new().compress_vec(&data)?)
    }
}

/// Errors that can occur when encoding a payload envelope.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PayloadEnvelopeEncodeError {
    /// Wrong versions of the payload.
    #[error("Wrong version of the payload")]
    WrongVersion,
    /// Missing required data (e.g. parent beacon block root for V3+ payloads).
    #[error("Missing required data")]
    MissingData,
    /// The signature cannot be encoded in this envelope version: versions v1 to v4 carry only
    /// secp256k1 signatures, and v5 only schemes that sign blocks ([`base_common_pq::PqScheme::signs_blocks`]).
    #[error("Signature scheme not supported by this envelope version")]
    UnsupportedSignature,
    /// A post-quantum public key or signature does not have its scheme's exact length.
    #[error("Post-quantum key or signature length does not match its scheme")]
    MalformedSignature,
    /// An error occurred during snap encoding.
    #[error(transparent)]
    #[cfg(feature = "std")]
    SnapEncoding(#[from] snap::Error),
}

/// Errors that can occur when decoding a payload envelope.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PayloadEnvelopeError {
    /// The snappy encoding is broken.
    #[error("Broken snappy encoding")]
    BrokenSnappyEncoding,
    /// The signature is invalid.
    #[error("Invalid signature")]
    InvalidSignature,
    /// The SSZ encoding is broken.
    #[error("Broken SSZ encoding")]
    BrokenSszEncoding,
    /// The payload envelope is of invalid length.
    #[error("Invalid length")]
    InvalidLength,
    /// The tagged signature names a scheme that is not supported.
    #[error("Unknown signature scheme {0:#04x}")]
    UnknownSignatureScheme(u8),
    /// The epoch signature names a root scheme that cannot certify epochs.
    #[error("Unknown epoch root scheme {0:#04x}")]
    UnknownEpochRootScheme(u8),
    /// The epoch signature's leaf is outside the tree, or its certificate's validity window is
    /// malformed or does not cover the payload's timestamp.
    #[error("Epoch signature out of bounds")]
    EpochOutOfBounds,
    /// The declared decompressed size exceeds [`MAX_DECOMPRESSED_ENVELOPE_BYTES`].
    #[error("Decoded payload too large: {given} > {max}")]
    DecodedTooLarge {
        /// Declared decoded size in bytes.
        given: usize,
        /// Maximum allowed decoded size in bytes.
        max: usize,
    },
}

impl From<alloy_primitives::SignatureError> for PayloadEnvelopeError {
    fn from(_: alloy_primitives::SignatureError) -> Self {
        Self::InvalidSignature
    }
}

#[cfg(feature = "std")]
impl From<snap::Error> for PayloadEnvelopeError {
    fn from(_: snap::Error) -> Self {
        Self::BrokenSnappyEncoding
    }
}

#[cfg(feature = "std")]
impl From<ssz::DecodeError> for PayloadEnvelopeError {
    fn from(_: ssz::DecodeError) -> Self {
        Self::BrokenSszEncoding
    }
}

/// Represents the Keccak256 hash of the block
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct PayloadHash(pub B256);

impl From<&[u8]> for PayloadHash {
    /// Returns the Keccak256 hash of a sequence of bytes
    fn from(value: &[u8]) -> Self {
        Self(keccak256(value))
    }
}

impl PayloadHash {
    /// The expected message that should be signed by the unsafe block signer.
    pub fn signature_message(&self, chain_id: u64) -> B256 {
        let domain = B256::ZERO.as_slice();
        let chain_id = B256::left_padding_from(&chain_id.to_be_bytes()[..]);
        let payload_hash = self.0.as_slice();
        keccak256([domain, chain_id.as_slice(), payload_hash].concat())
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::b256;
    #[cfg(feature = "std")]
    use alloy_primitives::hex;
    #[cfg(feature = "std")]
    use base_common_pq::{EpochCertificate, EpochSignature, PqScheme, PqSigner};
    #[cfg(feature = "std")]
    use ssz::{Decode, Encode};

    use super::*;

    #[test]
    #[cfg(feature = "std")]
    fn test_roundtrip_encode_rpc_execution_payload_envelope() {
        let data = hex!(
            "00000000000000000000000000000000000000000000000000000000000001230000000000000000000000000000000000000000000000000000000000000123000000000000000000000000000000000000045600000000000000000000000000000000000000000000000000000000000007890000000000000000000000000000000000000000000000000000000000000abc0d0e0f000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000111de000000000000004d01000000000000bc010000000000002b02000000000000300200000903000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000088832020000380200000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001236666040000009999"
        );

        let payload = BaseExecutionPayloadEnvelope::from_ssz_bytes(&data).unwrap();
        let serialized = payload.as_ssz_bytes();
        assert_eq!(data, &serialized[..]);
    }

    #[test]
    #[cfg(feature = "serde")]
    fn test_serde_roundtrip_base_execution_payload_envelope() {
        let envelope_str = r#"{
            "executionPayload": {"parentHash":"0xe927a1448525fb5d32cb50ee1408461a945ba6c39bd5cf5621407d500ecc8de9","feeRecipient":"0x0000000000000000000000000000000000000000","stateRoot":"0x10f8a0830000e8edef6d00cc727ff833f064b1950afd591ae41357f97e543119","receiptsRoot":"0x56e81f171bcc55a6ff8345e692c0f86e5b48e01b996cadc001622fb5e363b421","logsBloom":"0x00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000","prevRandao":"0xe0d8b4521a7da1582a713244ffb6a86aa1726932087386e2dc7973f43fc6cb24","blockNumber":"0x1","gasLimit":"0x2ffbd2","gasUsed":"0x0","timestamp":"0x1235","extraData":"0xd883010d00846765746888676f312e32312e30856c696e7578","baseFeePerGas":"0x342770c0","blockHash":"0x44d0fa5f2f73a938ebb96a2a21679eb8dea3e7b7dd8fd9f35aa756dda8bf0a8a","transactions":[],"withdrawals":[],"blobGasUsed":"0x0","excessBlobGas":"0x0","withdrawalsRoot":"0x10f8a0830000e8edef6d00cc727ff833f064b1950afd591ae41357f97e543119"},
            "parentBeaconBlockRoot": "0x9999999999999999999999999999999999999999999999999999999999999999"
        }"#;

        let envelope: BaseExecutionPayloadEnvelope = serde_json::from_str(envelope_str).unwrap();
        let expected = b256!("9999999999999999999999999999999999999999999999999999999999999999");
        assert_eq!(envelope.parent_beacon_block_root.unwrap(), expected);
        let _ = serde_json::to_string(&envelope).unwrap();
    }

    #[test]
    fn test_signature_message() {
        let inner = b256!("9999999999999999999999999999999999999999999999999999999999999999");
        let hash = PayloadHash::from(inner.as_slice());
        let chain_id = 10;
        let expected = b256!("44a0e2b1aba1aae1771eddae1dcd2ad18a8cdac8891517153f03253e49d3f206");
        assert_eq!(hash.signature_message(chain_id), expected);
    }

    #[test]
    fn test_inner_payload_hash() {
        arbtest::arbtest(|u| {
            let inner = B256::from(u.arbitrary::<[u8; 32]>()?);
            let hash = PayloadHash::from(inner.as_slice());
            assert_eq!(hash.0, keccak256(inner.as_slice()));
            Ok(())
        });
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_roundtrip_encode_envelope_v1() {
        let data = hex::decode("0xbd04f043128457c6ccf35128497167442bcc0f8cce78cda8b366e6a12e526d938d1e4c1046acffffbfc542a7e212bb7d80d3a4b2f84f7b196d935398a24eb84c519789b401000000fe0300fe0300fe0300fe0300fe0300fe0300a203000c4a8fd56621ad04fc0101067601008ce60be0005b220117c32c0f3b394b346c2aa42cfa8157cd41f891aa0bec485a62fc010000").unwrap();
        let payload_envelop = NetworkPayloadEnvelope::decode_v1(&data).unwrap();
        assert_eq!(1725271882, payload_envelop.payload.timestamp());
        let encoded = payload_envelop.encode_v1().unwrap();
        assert_eq!(data, encoded);
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_roundtrip_encode_envelope_v2() {
        let data = hex::decode("0xc104f0433805080eb36c0b130a7cc1dc74c3f721af4e249aa6f61bb89d1557143e971bb738a3f3b98df7c457e74048e9d2d7e5cd82bb45e3760467e2270e9db86d1271a700000000fe0300fe0300fe0300fe0300fe0300fe0300a203000c6b89d46525ad000205067201009cda69cb5b9b73fc4eb2458b37d37f04ff507fe6c9cd2ab704a05ea9dae3cd61760002000000020000").unwrap();
        let payload_envelop = NetworkPayloadEnvelope::decode_v2(&data).unwrap();
        assert_eq!(1708427627, payload_envelop.payload.timestamp());
        let encoded = payload_envelop.encode_v2().unwrap();
        assert_eq!(data, encoded);
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_encode_v3_missing_parent_beacon_block_root() {
        let data = hex::decode("0xf104f0434442b9eb38b259f5b23826e6b623e829d2fb878dac70187a1aecf42a3f9bedfd29793d1fcb5822324be0d3e12340a95855553a65d64b83e5579dffb31470df5d010000006a03000412346a1d00fe0100fe0100fe0100fe0100fe0100fe01004201000cc588d465219504100201067601007cfece77b89685f60e3663b6e0faf2de0734674eb91339700c4858c773a8ff921e014401043e0100").unwrap();
        let mut envelope = NetworkPayloadEnvelope::decode_v3(&data).unwrap();
        envelope.parent_beacon_block_root = None;
        assert_eq!(envelope.encode_v3(), Err(PayloadEnvelopeEncodeError::MissingData));
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_encode_v4_missing_parent_beacon_block_root() {
        let data = hex::decode("0x9105f043cee25401b6853202950d1d8a082f31a80c4fef5782c049a731f5d104b1b9b9aa7618605b420438ae98b44c8aaaebd482854473c2ae57c079286bb634bece5210000000006a03000412346a1d00fe0100fe0100fe0100fe0100fe0100fe01004201000c5766d26721950430020106f6010001440104b60100049876").unwrap();
        let mut envelope = NetworkPayloadEnvelope::decode_v4(&data).unwrap();
        envelope.parent_beacon_block_root = None;
        assert_eq!(envelope.encode_v4(), Err(PayloadEnvelopeEncodeError::MissingData));
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_roundtrip_encode_envelope_v3() {
        let data = hex::decode("0xf104f0434442b9eb38b259f5b23826e6b623e829d2fb878dac70187a1aecf42a3f9bedfd29793d1fcb5822324be0d3e12340a95855553a65d64b83e5579dffb31470df5d010000006a03000412346a1d00fe0100fe0100fe0100fe0100fe0100fe01004201000cc588d465219504100201067601007cfece77b89685f60e3663b6e0faf2de0734674eb91339700c4858c773a8ff921e014401043e0100").unwrap();
        let payload_envelop = NetworkPayloadEnvelope::decode_v3(&data).unwrap();
        assert_eq!(1708427461, payload_envelop.payload.timestamp());
        let encoded = payload_envelop.encode_v3().unwrap();
        assert_eq!(data, encoded);
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_roundtrip_encode_envelope_v4() {
        let data = hex::decode("0x9105f043cee25401b6853202950d1d8a082f31a80c4fef5782c049a731f5d104b1b9b9aa7618605b420438ae98b44c8aaaebd482854473c2ae57c079286bb634bece5210000000006a03000412346a1d00fe0100fe0100fe0100fe0100fe0100fe01004201000c5766d26721950430020106f6010001440104b60100049876").unwrap();
        let payload_envelop = NetworkPayloadEnvelope::decode_v4(&data).unwrap();
        assert_eq!(1741842007, payload_envelop.payload.timestamp());
        let encoded = payload_envelop.encode_v4().unwrap();
        assert_eq!(data, encoded);
    }

    /// The v4 fixture of `test_roundtrip_encode_envelope_v4`, decoded.
    #[cfg(feature = "std")]
    fn v4_fixture() -> NetworkPayloadEnvelope {
        let data = hex::decode("0x9105f043cee25401b6853202950d1d8a082f31a80c4fef5782c049a731f5d104b1b9b9aa7618605b420438ae98b44c8aaaebd482854473c2ae57c079286bb634bece5210000000006a03000412346a1d00fe0100fe0100fe0100fe0100fe0100fe01004201000c5766d26721950430020106f6010001440104b60100049876").unwrap();
        NetworkPayloadEnvelope::decode_v4(&data).unwrap()
    }

    #[cfg(feature = "std")]
    fn pq_signature(scheme: PqScheme, message: &B256) -> BlockSignature {
        let signer = PqSigner::from_seed(scheme, [7; 32]);
        BlockSignature::Pq {
            scheme,
            public_key: Bytes::copy_from_slice(signer.public_key()),
            signature: signer.sign(message).into(),
        }
    }

    #[cfg(feature = "std")]
    fn compress(data: &[u8]) -> Vec<u8> {
        snap::raw::Encoder::new().compress_vec(data).unwrap()
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_roundtrip_encode_envelope_v5_for_every_scheme() {
        let mut envelope = v4_fixture();
        let message = envelope.payload_hash.signature_message(10);
        let signatures = [
            (BlockSignature::from(Signature::test_signature()), 1 + 65),
            (pq_signature(PqScheme::Falcon512, &message), 1 + 897 + 666),
            (pq_signature(PqScheme::LeanSphincs, &message), 1 + 32 + 7740),
            (pq_signature(PqScheme::MlDsa44, &message), 1 + 1312 + 2420),
            (pq_signature(PqScheme::MlDsa65, &message), 1 + 1952 + 3309),
            (pq_signature(PqScheme::MlDsa87, &message), 1 + 2592 + 4627),
            (pq_signature(PqScheme::SlhDsaSha2128s, &message), 1 + 32 + 7856),
            (pq_signature(PqScheme::SlhDsaSha2128f, &message), 1 + 32 + 17088),
            (pq_signature(PqScheme::SlhDsaShake128s, &message), 1 + 32 + 7856),
            (pq_signature(PqScheme::SlhDsaShake128f, &message), 1 + 32 + 17088),
        ];
        let v4_prefix_len = 65;
        let v4_decompressed_len =
            snap::raw::decompress_len(&envelope.encode_v4().unwrap()).unwrap();

        for (signature, prefix_len) in signatures {
            envelope.signature = signature;
            let encoded = envelope.encode_v5().unwrap();
            assert_eq!(
                snap::raw::decompress_len(&encoded).unwrap(),
                v4_decompressed_len - v4_prefix_len + prefix_len
            );
            assert_eq!(NetworkPayloadEnvelope::decode_v5(&encoded).unwrap(), envelope);
        }
    }

    /// A well-formed epoch signature: the codec splits fields by length and verifies nothing.
    #[cfg(feature = "std")]
    fn epoch_signature(root_scheme: PqScheme) -> BlockSignature {
        BlockSignature::Epoch(Box::new(EpochSignature {
            certificate: EpochCertificate {
                root_scheme,
                root_public_key: vec![1; root_scheme.public_key_len()].into(),
                signature: vec![2; root_scheme.signature_len()].into(),
                // Covers the timestamp of `v4_fixture`.
                valid_from: 1_741_842_000,
                valid_until: 1_741_842_060,
                pub_seed: B256::repeat_byte(5),
                epoch_root: B256::repeat_byte(6),
            },
            leaf_index: 7,
            randomizer: B256::repeat_byte(8),
            wots: core::array::from_fn(|index| B256::repeat_byte(index as u8)),
            auth_path: core::array::from_fn(|index| B256::repeat_byte(0x80 | index as u8)),
        }))
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_roundtrip_encode_envelope_v5_epoch_signature_for_every_root_scheme() {
        let mut envelope = v4_fixture();
        let v4_body_len = snap::raw::decompress_len(&envelope.encode_v4().unwrap()).unwrap() - 65;
        for (root_scheme, prefix_len) in [
            (PqScheme::Falcon512, 1 + 4_144),
            (PqScheme::LeanSphincs, 1 + 10_353),
            (PqScheme::SlhDsaSha2128s, 1 + 10_469),
            (PqScheme::MlDsa44, 1 + 6_313),
            (PqScheme::MlDsa65, 1 + 7_842),
            (PqScheme::MlDsa87, 1 + 9_800),
            (PqScheme::SlhDsaSha2128f, 1 + 19_701),
            (PqScheme::SlhDsaShake128s, 1 + 10_469),
            (PqScheme::SlhDsaShake128f, 1 + 19_701),
            (PqScheme::Faest128s, 1 + 6_679),
            (PqScheme::Faest128f, 1 + 7_783),
        ] {
            envelope.signature = epoch_signature(root_scheme);
            let encoded = envelope.encode_v5().unwrap();
            assert_eq!(snap::raw::decompress_len(&encoded).unwrap(), prefix_len + v4_body_len);
            assert_eq!(NetworkPayloadEnvelope::decode_v5(&encoded).unwrap(), envelope);
        }
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_v5_epoch_prefix_is_rejected_before_the_payload() {
        let body = [0u8; 64];
        let mut valid = Vec::new();
        epoch_signature(PqScheme::Falcon512).encode_tagged(&mut valid).unwrap();

        for root_scheme in [0x00, PqScheme::P521.id(), 0x04, BlockSignature::EPOCH_ID] {
            let mut prefix = valid.clone();
            prefix[1] = root_scheme;
            assert_eq!(
                NetworkPayloadEnvelope::decode_v5(&compress(&[prefix, body.to_vec()].concat())),
                Err(PayloadEnvelopeError::UnknownEpochRootScheme(root_scheme))
            );
        }
        for truncated in [&valid[..1], &valid[..2], &valid[..valid.len() - 1]] {
            assert_eq!(
                NetworkPayloadEnvelope::decode_v5(&compress(truncated)),
                Err(PayloadEnvelopeError::InvalidLength)
            );
        }
        // An extra byte shifts the parent beacon block root and payload, so the payload fails.
        let oversized = [valid, vec![0], body.to_vec()].concat();
        assert!(NetworkPayloadEnvelope::decode_v5(&compress(&oversized)).is_err());
    }

    /// Bounds invalid at every timestamp fail on the prefix alone, so a malformed signature costs
    /// no payload decoding or hashing; a window missing the payload's timestamp fails right after
    /// the payload is decoded.
    #[test]
    #[cfg(feature = "std")]
    fn test_v5_epoch_bounds_are_rejected_before_the_payload_is_hashed() {
        let BlockSignature::Epoch(valid) = epoch_signature(PqScheme::Falcon512) else {
            unreachable!("an epoch signature")
        };
        let unparseable_body = [0xffu8; 64];
        let out_of_bounds: [fn(&mut EpochSignature); 3] = [
            |epoch| epoch.leaf_index = 1_024,
            |epoch| epoch.certificate.valid_until = epoch.certificate.valid_from - 1,
            |epoch| {
                epoch.certificate.valid_until =
                    epoch.certificate.valid_from + EpochCertificate::MAX_VALIDITY_SECS + 1;
            },
        ];
        for tamper in out_of_bounds {
            let mut epoch = valid.clone();
            tamper(&mut epoch);
            let mut prefix = Vec::new();
            BlockSignature::Epoch(epoch).encode_tagged(&mut prefix).unwrap();
            assert_eq!(
                NetworkPayloadEnvelope::decode_v5(&compress(
                    &[prefix, unparseable_body.to_vec()].concat()
                )),
                Err(PayloadEnvelopeError::EpochOutOfBounds)
            );
        }

        let mut envelope = v4_fixture();
        let timestamp = envelope.payload.timestamp();
        for (valid_from, valid_until) in
            [(timestamp + 1, timestamp + 2), (timestamp - 2, timestamp - 1)]
        {
            let mut epoch = valid.clone();
            (epoch.certificate.valid_from, epoch.certificate.valid_until) =
                (valid_from, valid_until);
            envelope.signature = BlockSignature::Epoch(epoch);
            assert_eq!(
                NetworkPayloadEnvelope::decode_v5(&envelope.encode_v5().unwrap()),
                Err(PayloadEnvelopeError::EpochOutOfBounds)
            );
        }
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_encode_v5_rejects_epoch_certificates_of_the_wrong_shape() {
        let mut envelope = v4_fixture();
        let BlockSignature::Epoch(mut epoch) = epoch_signature(PqScheme::Falcon512) else {
            unreachable!("an epoch signature")
        };
        epoch.certificate.signature = vec![0; 665].into();
        envelope.signature = BlockSignature::Epoch(epoch.clone());
        assert_eq!(envelope.encode_v5(), Err(PayloadEnvelopeEncodeError::MalformedSignature));

        epoch.certificate.root_scheme = PqScheme::P521;
        epoch.certificate.root_public_key = vec![0; 67].into();
        epoch.certificate.signature = vec![0; 132].into();
        envelope.signature = BlockSignature::Epoch(epoch);
        assert_eq!(envelope.encode_v5(), Err(PayloadEnvelopeEncodeError::MalformedSignature));
        assert_eq!(envelope.encode_v4(), Err(PayloadEnvelopeEncodeError::UnsupportedSignature));
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_decode_v5_rejects_malformed_signature_prefix() {
        let falcon = PqScheme::Falcon512;
        let body = [0u8; 64];
        let cases: [(Vec<u8>, PayloadEnvelopeError); 5] = [
            (vec![], PayloadEnvelopeError::InvalidLength),
            ([&[0x0c][..], &body].concat(), PayloadEnvelopeError::UnknownSignatureScheme(0x0c)),
            (
                [&[falcon.id()][..], &vec![0; falcon.public_key_len() - 1]].concat(),
                PayloadEnvelopeError::InvalidLength,
            ),
            (
                [
                    &[falcon.id()][..],
                    &vec![0; falcon.public_key_len() + falcon.signature_len() - 1],
                ]
                .concat(),
                PayloadEnvelopeError::InvalidLength,
            ),
            (
                [&[BlockSignature::SECP256K1_ID][..], &[1; 64]].concat(),
                PayloadEnvelopeError::InvalidLength,
            ),
        ];
        for (decompressed, expected) in cases {
            assert_eq!(
                NetworkPayloadEnvelope::decode_v5(&compress(&decompressed)),
                Err(expected),
                "prefix of {} bytes",
                decompressed.len()
            );
        }

        // A complete prefix still needs the parent beacon block root and a payload.
        let mut prefix = Vec::new();
        pq_signature(falcon, &B256::ZERO).encode_tagged(&mut prefix).unwrap();
        assert_eq!(
            NetworkPayloadEnvelope::decode_v5(&compress(&[prefix, vec![0; 32]].concat())),
            Err(PayloadEnvelopeError::InvalidLength)
        );
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_encode_v5_rejects_pq_fields_of_the_wrong_length() {
        for scheme in PqScheme::ALL.into_iter().filter(|scheme| scheme.signs_blocks()) {
            let (key_len, signature_len) = (scheme.public_key_len(), scheme.signature_len());
            for (key_len, signature_len) in [
                (key_len - 1, signature_len),
                (key_len + 1, signature_len),
                (key_len, signature_len - 1),
                (key_len, signature_len + 1),
            ] {
                let mut envelope = v4_fixture();
                envelope.signature = BlockSignature::Pq {
                    scheme,
                    public_key: vec![0; key_len].into(),
                    signature: vec![0; signature_len].into(),
                };
                assert_eq!(
                    envelope.encode_v5(),
                    Err(PayloadEnvelopeEncodeError::MalformedSignature)
                );
            }
        }
    }

    /// Block signing is restricted to Falcon-512, leanSPHINCS, ML-DSA and SLH-DSA: v5 neither
    /// encodes nor decodes a signature of FAEST or P-521, even one of exact lengths.
    #[test]
    #[cfg(feature = "std")]
    fn test_v5_rejects_schemes_that_do_not_sign_blocks() {
        for scheme in PqScheme::ALL.into_iter().filter(|scheme| !scheme.signs_blocks()) {
            let mut envelope = v4_fixture();
            envelope.signature = BlockSignature::Pq {
                scheme,
                public_key: vec![0; scheme.public_key_len()].into(),
                signature: vec![0; scheme.signature_len()].into(),
            };
            assert_eq!(envelope.encode_v5(), Err(PayloadEnvelopeEncodeError::UnsupportedSignature));

            let prefix = [
                &[scheme.id()][..],
                &vec![0; scheme.public_key_len() + scheme.signature_len() + 32 + 64],
            ]
            .concat();
            assert_eq!(
                NetworkPayloadEnvelope::decode_v5(&compress(&prefix)),
                Err(PayloadEnvelopeError::UnknownSignatureScheme(scheme.id()))
            );
        }
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_pre_v5_envelopes_reject_pq_signatures() {
        let mut envelope = v4_fixture();
        envelope.signature = pq_signature(PqScheme::Falcon512, &B256::ZERO);
        assert_eq!(envelope.encode_v4(), Err(PayloadEnvelopeEncodeError::UnsupportedSignature));
    }

    #[test]
    #[cfg(feature = "std")]
    fn test_decode_rejects_oversized_decompressed_payload() {
        let huge = vec![0u8; MAX_DECOMPRESSED_ENVELOPE_BYTES + 1];
        let bomb = snap::raw::Encoder::new().compress_vec(&huge).unwrap();

        let declared = snap::raw::decompress_len(&bomb).unwrap();
        assert!(declared > MAX_DECOMPRESSED_ENVELOPE_BYTES);
        assert!(bomb.len() < MAX_DECOMPRESSED_ENVELOPE_BYTES);

        for result in [
            NetworkPayloadEnvelope::decode_v1(&bomb),
            NetworkPayloadEnvelope::decode_v2(&bomb),
            NetworkPayloadEnvelope::decode_v3(&bomb),
            NetworkPayloadEnvelope::decode_v4(&bomb),
            NetworkPayloadEnvelope::decode_v5(&bomb),
        ] {
            assert!(matches!(
                result,
                Err(PayloadEnvelopeError::DecodedTooLarge { given, max })
                    if given == declared && max == MAX_DECOMPRESSED_ENVELOPE_BYTES
            ));
        }
    }
}
