//! The sequencer's signature over an unsafe block, as carried on consensus p2p.

use alloc::{boxed::Box, vec::Vec};

use alloy_primitives::{Bytes, Signature};
use base_common_pq::{EpochDecodeError, EpochSignature, PqScheme};

use crate::{PayloadEnvelopeEncodeError, PayloadEnvelopeError};

/// The sequencer's signature over an unsafe block.
///
/// Envelope versions v1 to v4 carry only [`Self::Secp256k1`]. Version v5 carries any variant, encoded
/// as a tagged signature: `scheme_id(1) || public_key || signature`, where `scheme_id` is `0x00` for
/// secp256k1 (no public key, 65-byte signature) or [`PqScheme::id`] (exact key and signature
/// lengths of the scheme). Only schemes for which [`PqScheme::signs_blocks`] holds are encodable.
/// `scheme_id` [`Self::EPOCH_ID`] carries an [`EpochSignature`] (`docs/pq/SPEC.md`, section 7.1),
/// whose prefix length is exact for its root scheme. Epoch signatures are block-only: no
/// transaction encoding accepts them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockSignature {
    /// A recoverable secp256k1 signature.
    Secp256k1(Signature),
    /// A post-quantum signature with the public key it verifies under.
    Pq {
        /// The signature scheme.
        scheme: PqScheme,
        /// The encoded public key, exactly [`PqScheme::public_key_len`] bytes.
        public_key: Bytes,
        /// The encoded signature, exactly [`PqScheme::signature_len`] bytes.
        signature: Bytes,
    },
    /// A one-time signature of a certified epoch tree, boxed because it takes 4,145 to 10,470 bytes.
    Epoch(Box<EpochSignature>),
}

impl From<Signature> for BlockSignature {
    fn from(signature: Signature) -> Self {
        Self::Secp256k1(signature)
    }
}

impl BlockSignature {
    /// The `scheme_id` of a secp256k1 signature in the tagged encoding.
    pub const SECP256K1_ID: u8 = 0x00;

    /// The `scheme_id` of an [`EpochSignature`] in the tagged encoding.
    pub const EPOCH_ID: u8 = 0x10;

    /// Length of an encoded secp256k1 signature: `r || s || v`.
    pub const SECP256K1_LEN: usize = 65;

    /// The secp256k1 signature, if this is one.
    pub const fn as_secp256k1(&self) -> Option<&Signature> {
        match self {
            Self::Secp256k1(signature) => Some(signature),
            Self::Pq { .. } | Self::Epoch(_) => None,
        }
    }

    /// The fixed 65-byte `r || s || v` prefix of envelope versions v1 to v4, with `v` as 0 or 1.
    pub fn secp256k1_bytes(&self) -> Result<[u8; Self::SECP256K1_LEN], PayloadEnvelopeEncodeError> {
        let signature =
            self.as_secp256k1().ok_or(PayloadEnvelopeEncodeError::UnsupportedSignature)?;
        let mut bytes = signature.as_bytes();
        bytes[64] = signature.v() as u8;
        Ok(bytes)
    }

    /// Appends the tagged encoding to `buf`.
    ///
    /// Rejects a PQ signature of a scheme that does not sign blocks, and a PQ or epoch signature whose
    /// key or signature length differs from its scheme's, since the decoder splits the fields at
    /// those lengths.
    pub fn encode_tagged(&self, buf: &mut Vec<u8>) -> Result<(), PayloadEnvelopeEncodeError> {
        match self {
            Self::Secp256k1(signature) => {
                buf.push(Self::SECP256K1_ID);
                buf.extend_from_slice(&signature.as_bytes()[..64]);
                buf.push(signature.v() as u8);
            }
            Self::Pq { scheme, .. } if !scheme.signs_blocks() => {
                return Err(PayloadEnvelopeEncodeError::UnsupportedSignature);
            }
            Self::Pq { scheme, public_key, signature } => {
                if public_key.len() != scheme.public_key_len()
                    || signature.len() != scheme.signature_len()
                {
                    return Err(PayloadEnvelopeEncodeError::MalformedSignature);
                }
                buf.push(scheme.id());
                buf.extend_from_slice(public_key);
                buf.extend_from_slice(signature);
            }
            Self::Epoch(epoch) => {
                if !epoch.certificate.is_encodable() {
                    return Err(PayloadEnvelopeEncodeError::MalformedSignature);
                }
                buf.push(Self::EPOCH_ID);
                epoch.encode(buf);
            }
        }
        Ok(())
    }

    /// Decodes a tagged signature from the start of `data`, returning it and the remaining bytes.
    ///
    /// Rejects empty input, an unknown `scheme_id` or one of a scheme that does not sign blocks, and
    /// input shorter than the scheme's exact key and signature lengths. An epoch signature is likewise
    /// rejected for an unknown root scheme, a prefix shorter than its exact length, or a leaf or
    /// validity window out of bounds at every timestamp. Performs no signature verification.
    pub fn decode_tagged(data: &[u8]) -> Result<(Self, &[u8]), PayloadEnvelopeError> {
        let (&scheme_id, rest) = data.split_first().ok_or(PayloadEnvelopeError::InvalidLength)?;
        if scheme_id == Self::SECP256K1_ID {
            let (signature, rest) = rest
                .split_at_checked(Self::SECP256K1_LEN)
                .ok_or(PayloadEnvelopeError::InvalidLength)?;
            return Ok((Self::Secp256k1(Signature::try_from(signature)?), rest));
        }
        if scheme_id == Self::EPOCH_ID {
            let (epoch, rest) = EpochSignature::decode(rest).map_err(|error| match error {
                EpochDecodeError::UnknownRootScheme(id) => {
                    PayloadEnvelopeError::UnknownEpochRootScheme(id)
                }
                EpochDecodeError::Truncated => PayloadEnvelopeError::InvalidLength,
                EpochDecodeError::OutOfBounds => PayloadEnvelopeError::EpochOutOfBounds,
            })?;
            return Ok((Self::Epoch(Box::new(epoch)), rest));
        }
        let scheme = PqScheme::from_id(scheme_id)
            .filter(|scheme| scheme.signs_blocks())
            .ok_or(PayloadEnvelopeError::UnknownSignatureScheme(scheme_id))?;
        let (public_key, rest) = rest
            .split_at_checked(scheme.public_key_len())
            .ok_or(PayloadEnvelopeError::InvalidLength)?;
        let (signature, rest) = rest
            .split_at_checked(scheme.signature_len())
            .ok_or(PayloadEnvelopeError::InvalidLength)?;
        Ok((
            Self::Pq {
                scheme,
                public_key: Bytes::copy_from_slice(public_key),
                signature: Bytes::copy_from_slice(signature),
            },
            rest,
        ))
    }
}
