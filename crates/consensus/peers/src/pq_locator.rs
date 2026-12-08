//! The `"pq"` ENR entry locating a peer's post-quantum identity.

use alloy_primitives::{B256, Bytes};
use base_common_pq::PqScheme;
use discv5::Enr;

/// A peer's advertised post-quantum identity (`docs/pq/SPEC.md`, section 7.2): the ENR entry
/// `"pq" = scheme_id(1) || PqNodeId(32)`.
///
/// The ENR is signed with the peer's secp256k1 key, so the locator is only a hint: the
/// `/base/pq-transport/1` handshake verifies that the peer holds the advertised identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PqEnrLocator {
    /// The peer identity's root scheme.
    pub scheme: PqScheme,
    /// The peer's `PqNodeId`.
    pub node_id: B256,
}

/// Why an ENR's `"pq"` entry is malformed.
#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum PqEnrLocatorError {
    /// The entry is not an RLP byte string.
    #[error("the pq ENR entry is not a byte string")]
    NotBytes,
    /// The entry is not exactly 33 bytes.
    #[error("the pq ENR entry is {0} bytes, not 33")]
    InvalidLength(usize),
    /// The scheme cannot identify peers.
    #[error("the pq ENR entry names unsupported scheme {0:#04x}")]
    UnsupportedScheme(u8),
}

impl PqEnrLocator {
    /// The ENR key of the entry.
    pub const PQ_ENR_KEY: &str = "pq";
    /// Length of the entry value, in bytes.
    pub const LEN: usize = 33;

    /// `scheme_id(1) || PqNodeId(32)`.
    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut value = [0; Self::LEN];
        value[0] = self.scheme.id();
        value[1..].copy_from_slice(self.node_id.as_slice());
        value
    }

    /// Decodes [`Self::encode`], rejecting other lengths and schemes that cannot identify peers.
    pub fn decode(value: &[u8]) -> Result<Self, PqEnrLocatorError> {
        let value: &[u8; Self::LEN] =
            value.try_into().map_err(|_| PqEnrLocatorError::InvalidLength(value.len()))?;
        let scheme = PqScheme::from_id(value[0])
            .filter(|scheme| scheme.certifies_epochs())
            .ok_or(PqEnrLocatorError::UnsupportedScheme(value[0]))?;
        Ok(Self { scheme, node_id: B256::from_slice(&value[1..]) })
    }

    /// The ENR's locator, `Ok(None)` if it has no `"pq"` entry.
    pub fn from_enr(enr: &Enr) -> Result<Option<Self>, PqEnrLocatorError> {
        enr.get_decodable::<Bytes>(Self::PQ_ENR_KEY)
            .map(|value| Self::decode(&value.map_err(|_| PqEnrLocatorError::NotBytes)?))
            .transpose()
    }

    /// Whether a node with `pq_required` set may dial the ENR's peer: always without
    /// `pq_required`, and otherwise only with a well-formed locator.
    pub fn admits(enr: &Enr, pq_required: bool) -> bool {
        !pq_required || matches!(Self::from_enr(enr), Ok(Some(_)))
    }
}

#[cfg(test)]
mod tests {
    use discv5::enr::CombinedKey;

    use super::*;

    const LOCATOR: PqEnrLocator =
        PqEnrLocator { scheme: PqScheme::LeanSphincs, node_id: B256::repeat_byte(0xab) };

    fn enr_with(value: Option<&[u8]>) -> Enr {
        let key = CombinedKey::generate_secp256k1();
        let mut builder = Enr::builder();
        if let Some(value) = value {
            builder.add_value(PqEnrLocator::PQ_ENR_KEY, &Bytes::copy_from_slice(value));
        }
        builder.build(&key).unwrap()
    }

    #[test]
    fn locator_round_trips_through_an_enr() {
        let enr = enr_with(Some(&LOCATOR.encode()));
        assert_eq!(PqEnrLocator::from_enr(&enr), Ok(Some(LOCATOR)));
        assert_eq!(PqEnrLocator::from_enr(&enr_with(None)), Ok(None));
    }

    #[test]
    fn malformed_entries_are_rejected() {
        let mut p521 = LOCATOR.encode();
        p521[0] = PqScheme::P521.id();
        assert_eq!(
            PqEnrLocator::from_enr(&enr_with(Some(&p521))),
            Err(PqEnrLocatorError::UnsupportedScheme(0x05))
        );
        assert_eq!(
            PqEnrLocator::from_enr(&enr_with(Some(&LOCATOR.encode()[..32]))),
            Err(PqEnrLocatorError::InvalidLength(32))
        );
    }

    #[test]
    fn pq_required_admits_only_enrs_with_a_well_formed_locator() {
        let with_locator = enr_with(Some(&LOCATOR.encode()));
        let without = enr_with(None);
        let malformed = enr_with(Some(&[0x05; 33]));
        assert!(PqEnrLocator::admits(&with_locator, true));
        assert!(!PqEnrLocator::admits(&without, true));
        assert!(!PqEnrLocator::admits(&malformed, true));
        for enr in [&with_locator, &without, &malformed] {
            assert!(PqEnrLocator::admits(enr, false));
        }
    }
}
