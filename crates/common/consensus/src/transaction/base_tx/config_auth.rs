//! Configurable-account authentication of a named Base transaction sender or
//! payer: a weighted set of owner keys against a configuration whose hash is
//! stored onchain.

use alloc::vec::Vec;

use alloy_primitives::{Address, B256, keccak256};
use alloy_rlp::{Decodable, Encodable, Header, RlpEncodable};
use base_common_pq::PqScheme;

use super::{TxBaseConstants, TxBasePqAuth};

/// One owner of a configurable account: `[owner_address, weight]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, RlpEncodable)]
pub struct TxBaseAccountOwner {
    /// A secp256k1 address or a post-quantum address.
    pub owner: Address,
    /// The owner's weight towards the threshold, at least 1.
    pub weight: u8,
}

/// A configurable account's configuration,
/// `rlp([salt, version, threshold, owners])`.
///
/// Only a well-formed configuration is ever decoded: 1 to
/// [`Self::MAX_OWNERS`] owners, strictly ascending by non-zero address, each
/// weight at least 1, weights summing to at most 255, and a threshold from 1
/// to that sum.
#[derive(Debug, Clone, PartialEq, Eq, RlpEncodable)]
pub struct TxBaseAccountConfig {
    /// Distinguishes accounts with the same owners.
    pub salt: B256,
    /// Incremented by every configuration change; owners sign over it.
    pub version: u64,
    /// The weight the signers must reach.
    pub threshold: u8,
    /// The owners, strictly ascending by address.
    pub owners: Vec<TxBaseAccountOwner>,
}

impl TxBaseAccountConfig {
    /// Maximum number of owners.
    pub const MAX_OWNERS: usize = 48;
    /// Domain prefix of [`Self::hash`].
    pub const CONFIG_DOMAIN: &'static [u8] = b"base:configurable-account:config";
    /// Domain prefix of [`Self::owner_digest`].
    pub const SIGNATURE_DOMAIN: &'static [u8] = b"base:configurable-account:signature";

    /// Decodes exactly one well-formed configuration from `encoded`. Returns
    /// `None` for trailing bytes, a non-canonical encoding, or a configuration
    /// outside the limits.
    pub fn decode_exact(mut encoded: &[u8]) -> Option<Self> {
        let config = Self::decode_from(&mut encoded)?;
        encoded.is_empty().then_some(config)
    }

    /// Decodes one well-formed configuration from the front of `buf`, stopping
    /// at the owner limit instead of allocating for an oversized list. Returns
    /// `None` for a non-canonical encoding or a configuration outside the
    /// limits.
    pub fn decode_from(buf: &mut &[u8]) -> Option<Self> {
        let mut fields = Rlp::list_payload(buf)?;
        let salt = B256::decode(&mut fields).ok()?;
        let version = u64::decode(&mut fields).ok()?;
        let threshold = u8::decode(&mut fields).ok()?;
        let mut entries = Rlp::list_payload(&mut fields)?;
        if !fields.is_empty() {
            return None;
        }
        let mut owners = Vec::new();
        while !entries.is_empty() {
            if owners.len() == Self::MAX_OWNERS {
                return None;
            }
            let mut entry = Rlp::list_payload(&mut entries)?;
            let owner = Address::decode(&mut entry).ok()?;
            let weight = u8::decode(&mut entry).ok()?;
            if !entry.is_empty() {
                return None;
            }
            owners.push(TxBaseAccountOwner { owner, weight });
        }
        let config = Self { salt, version, threshold, owners };
        config.is_well_formed().then_some(config)
    }

    /// Whether the owners and threshold are within the limits.
    pub fn is_well_formed(&self) -> bool {
        if self.owners.len() > Self::MAX_OWNERS {
            return false;
        }
        let weight_sum = self.weight_sum();
        self.owners.first().is_some_and(|first| !first.owner.is_zero())
            && self.owners.windows(2).all(|pair| pair[0].owner < pair[1].owner)
            && self.owners.iter().all(|owner| owner.weight >= 1)
            && weight_sum <= u32::from(u8::MAX)
            && self.threshold >= 1
            && u32::from(self.threshold) <= weight_sum
    }

    /// The sum of all owner weights. A `u32` cannot overflow for any slice a
    /// caller can build in memory.
    fn weight_sum(&self) -> u32 {
        self.owners.iter().map(|owner| u32::from(owner.weight)).sum()
    }

    /// The weight of `owner`, or `None` when it is not an owner.
    pub fn weight_of(&self, owner: Address) -> Option<u8> {
        let index = self.owners.binary_search_by_key(&owner, |entry| entry.owner).ok()?;
        Some(self.owners[index].weight)
    }

    /// The RLP encoding `rlp([salt, version, threshold, owners])`, as carried
    /// in an auth blob and in `updateConfig`'s `currentConfig`.
    pub fn encoded(&self) -> Vec<u8> {
        alloy_rlp::encode(self)
    }

    /// `config_hash(config) = keccak256(CONFIG_DOMAIN || rlp(config))`.
    pub fn hash(&self) -> B256 {
        keccak256(self.hash_preimage())
    }

    /// The preimage of [`Self::hash`], `CONFIG_DOMAIN || rlp(config)`, for a
    /// caller that meters the hashing.
    pub fn hash_preimage(&self) -> Vec<u8> {
        let mut preimage = Vec::with_capacity(Self::CONFIG_DOMAIN.len() + self.length());
        preimage.extend_from_slice(Self::CONFIG_DOMAIN);
        self.encode(&mut preimage);
        preimage
    }

    /// The account this configuration controls: the last 20 bytes of the hash
    /// of the same configuration at version 0.
    pub fn account(&self) -> Address {
        let genesis = Self { version: 0, ..self.clone() };
        Address::from_slice(&genesis.hash()[12..])
    }

    /// The digest every owner signs for `account` at this configuration's
    /// version: `keccak256(SIGNATURE_DOMAIN || signature_hash || account ||
    /// be64(version))`.
    pub fn owner_digest(&self, signature_hash: B256, account: Address) -> B256 {
        let mut preimage = Vec::with_capacity(Self::SIGNATURE_DOMAIN.len() + 32 + 20 + 8);
        preimage.extend_from_slice(Self::SIGNATURE_DOMAIN);
        preimage.extend_from_slice(signature_hash.as_slice());
        preimage.extend_from_slice(account.as_slice());
        preimage.extend_from_slice(&self.version.to_be_bytes());
        keccak256(preimage)
    }
}

/// One owner's proof in a configurable account's auth blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxBaseOwnerSignature<'a> {
    /// A 65-byte `r || s || v` secp256k1 signature; the owner is the recovered
    /// address.
    K1(&'a [u8]),
    /// A post-quantum `authenticator || public_key || signature`; the owner is
    /// the address of the public key.
    Pq(TxBasePqAuth<'a>),
}

impl TxBaseOwnerSignature<'_> {
    /// Length of a secp256k1 owner signature.
    pub const K1_LEN: usize = 65;

    /// The post-quantum scheme of this signature, `None` for secp256k1.
    pub const fn scheme(&self) -> Option<PqScheme> {
        match self {
            Self::K1(_) => None,
            Self::Pq(pq) => Some(pq.scheme),
        }
    }
}

/// A named sender's or payer's auth blob that selects
/// [`TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR`]:
/// `authenticator(20) || rlp([config, signatures])`.
///
/// Parsing checks the whole shape and verifies nothing: a well-formed
/// configuration, 1 to [`Self::MAX_SIGNATURES`] signatures, each exactly 65
/// bytes or an exact-length [`TxBasePqAuth`], canonical RLP and no trailing
/// bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxBaseConfigAuth<'a> {
    /// The configuration the signatures authorize under.
    pub config: TxBaseAccountConfig,
    /// The owner signatures, in wire order.
    pub signatures: Vec<TxBaseOwnerSignature<'a>>,
}

impl<'a> TxBaseConfigAuth<'a> {
    /// Maximum number of owner signatures.
    pub const MAX_SIGNATURES: usize = 8;

    /// Whether the leading 20 bytes of `auth` select the configurable-account
    /// authenticator, whatever the rest of the blob.
    pub fn is_selected_by(auth: &[u8]) -> bool {
        auth.starts_with(TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR.as_slice())
    }

    /// Parses `auth`. Returns `None` when it does not select the
    /// configurable-account authenticator or is malformed.
    pub fn parse(auth: &'a [u8]) -> Option<Self> {
        let mut blob =
            auth.strip_prefix(TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR.as_slice())?;
        let mut items = Rlp::list_payload(&mut blob)?;
        if !blob.is_empty() {
            return None;
        }
        let config = TxBaseAccountConfig::decode_from(&mut items)?;
        let mut entries = Rlp::list_payload(&mut items)?;
        if !items.is_empty() {
            return None;
        }
        let mut signatures = Vec::new();
        while !entries.is_empty() {
            if signatures.len() == Self::MAX_SIGNATURES {
                return None;
            }
            let signature = Rlp::string_payload(&mut entries)?;
            signatures.push(if signature.len() == TxBaseOwnerSignature::K1_LEN {
                TxBaseOwnerSignature::K1(signature)
            } else {
                TxBaseOwnerSignature::Pq(TxBasePqAuth::parse(signature)?)
            });
        }
        if signatures.is_empty() {
            return None;
        }
        Some(Self { config, signatures })
    }

    /// Encodes `authenticator || rlp([config, signatures])`, each signature an
    /// RLP byte string.
    pub fn encode(config: &TxBaseAccountConfig, signatures: &[&[u8]]) -> Vec<u8> {
        let signatures_header = Header {
            list: true,
            payload_length: signatures.iter().map(|signature| signature.length()).sum(),
        };
        let outer = Header {
            list: true,
            payload_length: config.length()
                + signatures_header.length()
                + signatures_header.payload_length,
        };
        let mut blob = TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR.to_vec();
        blob.reserve(outer.length() + outer.payload_length);
        outer.encode(&mut blob);
        config.encode(&mut blob);
        signatures_header.encode(&mut blob);
        for signature in signatures {
            signature.encode(&mut blob);
        }
        blob
    }
}

/// Bounded RLP item splitting.
struct Rlp;

impl Rlp {
    /// Splits the payload of the list at the front of `buf` off it.
    fn list_payload<'a>(buf: &mut &'a [u8]) -> Option<&'a [u8]> {
        Self::payload(buf, true)
    }

    /// Splits the payload of the byte string at the front of `buf` off it.
    fn string_payload<'a>(buf: &mut &'a [u8]) -> Option<&'a [u8]> {
        Self::payload(buf, false)
    }

    fn payload<'a>(buf: &mut &'a [u8], list: bool) -> Option<&'a [u8]> {
        let header = Header::decode(buf).ok()?;
        if header.list != list || buf.len() < header.payload_length {
            return None;
        }
        let (payload, rest) = buf.split_at(header.payload_length);
        *buf = rest;
        Some(payload)
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::*;

    fn owner(byte: u8, weight: u8) -> TxBaseAccountOwner {
        TxBaseAccountOwner { owner: Address::repeat_byte(byte), weight }
    }

    fn two_of_two() -> TxBaseAccountConfig {
        TxBaseAccountConfig {
            salt: B256::repeat_byte(0x5a),
            version: 0,
            threshold: 2,
            owners: vec![owner(0x11, 1), owner(0x22, 1)],
        }
    }

    fn filler(len: usize) -> Vec<u8> {
        vec![0xab; len]
    }

    fn pq_filler(scheme: PqScheme) -> Vec<u8> {
        let mut blob = scheme.authenticator().to_vec();
        blob.resize(20 + scheme.public_key_len() + scheme.signature_len(), 0xab);
        blob
    }

    /// RLP list of already-encoded items.
    fn list(items: &[&[u8]]) -> Vec<u8> {
        let payload: Vec<u8> = items.concat();
        let mut out = Vec::new();
        Header { list: true, payload_length: payload.len() }.encode(&mut out);
        out.extend_from_slice(&payload);
        out
    }

    fn rlp(value: impl Encodable) -> Vec<u8> {
        alloy_rlp::encode(value)
    }

    /// The configuration encoding from raw field encodings.
    fn raw_config(version: &[u8], threshold: &[u8], owners: &[TxBaseAccountOwner]) -> Vec<u8> {
        let owners: Vec<Vec<u8>> = owners.iter().map(rlp).collect();
        let owners: Vec<&[u8]> = owners.iter().map(Vec::as_slice).collect();
        list(&[&rlp(B256::repeat_byte(0x5a)), version, threshold, &list(&owners)])
    }

    /// The spec's 2-of-2 blob lengths: 1,763 bytes with a Falcon-512 owner and
    /// 7,972 with a leanSPHINCS owner, beside a 65-byte secp256k1 signature.
    #[test]
    fn two_of_two_blob_lengths_match_the_spec() {
        for (scheme, len) in [(PqScheme::Falcon512, 1_763), (PqScheme::LeanSphincs, 7_972)] {
            let pq = pq_filler(scheme);
            let blob = TxBaseConfigAuth::encode(&two_of_two(), &[&filler(65), &pq]);
            assert_eq!(blob.len(), len, "{scheme:?}");
            let parsed = TxBaseConfigAuth::parse(&blob).expect("well formed");
            assert_eq!(parsed.config, two_of_two());
            assert_eq!(
                parsed.signatures.iter().map(TxBaseOwnerSignature::scheme).collect::<Vec<_>>(),
                [None, Some(scheme)]
            );
        }
    }

    /// The spec's largest blob, 63,541 bytes: 48 owners and 8 leanSPHINCS
    /// signatures, with the widest version, threshold and weight encodings
    /// (only one weight can reach the two-byte encoding of 128 and above).
    #[test]
    fn largest_blob_parses_and_matches_the_spec_bound() {
        let owners =
            (1..=48u8).map(|byte| owner(byte, if byte == 1 { 208 } else { 1 })).collect::<Vec<_>>();
        let config = TxBaseAccountConfig {
            salt: B256::repeat_byte(0xff),
            version: u64::MAX,
            threshold: u8::MAX,
            owners,
        };
        assert!(config.is_well_formed());
        let pq = pq_filler(PqScheme::LeanSphincs);
        let blob = TxBaseConfigAuth::encode(&config, &[pq.as_slice(); 8]);
        assert_eq!(blob.len(), 63_541);
        assert_eq!(TxBaseConfigAuth::parse(&blob).expect("well formed").signatures.len(), 8);
    }

    /// The account and digests follow the spec's formulas.
    #[test]
    fn hash_account_and_digest_follow_the_spec() {
        let config = TxBaseAccountConfig { version: 3, ..two_of_two() };
        let encoded = rlp(&config);
        let hash = keccak256([b"base:configurable-account:config".as_slice(), &encoded].concat());
        assert_eq!(config.hash(), hash);
        let genesis = rlp(two_of_two());
        let account_hash =
            keccak256([b"base:configurable-account:config".as_slice(), &genesis].concat());
        assert_eq!(config.account(), Address::from_slice(&account_hash[12..]));

        let signature_hash = B256::repeat_byte(0x01);
        let account = Address::repeat_byte(0x02);
        let digest = keccak256(
            [
                b"base:configurable-account:signature".as_slice(),
                signature_hash.as_slice(),
                account.as_slice(),
                &3u64.to_be_bytes(),
            ]
            .concat(),
        );
        assert_eq!(config.owner_digest(signature_hash, account), digest);
    }

    #[test]
    fn malformed_configurations_are_rejected() {
        let many = (1..=49u8).map(|byte| owner(byte, 1)).collect::<Vec<_>>();
        let cases: [(&str, Vec<TxBaseAccountOwner>, u8); 8] = [
            ("zero owners", vec![], 1),
            ("49 owners", many, 1),
            ("unsorted owners", vec![owner(0x22, 1), owner(0x11, 1)], 1),
            ("duplicate owners", vec![owner(0x11, 1), owner(0x11, 1)], 1),
            ("zero owner address", vec![owner(0x00, 1), owner(0x11, 1)], 1),
            ("zero weight", vec![owner(0x11, 0), owner(0x22, 1)], 1),
            ("weights above 255", vec![owner(0x11, 200), owner(0x22, 56)], 1),
            ("threshold above the weight sum", vec![owner(0x11, 1), owner(0x22, 1)], 3),
        ];
        for (case, owners, threshold) in cases {
            let encoded = raw_config(&rlp(0u64), &rlp(threshold), &owners);
            assert_eq!(TxBaseAccountConfig::decode_exact(&encoded), None, "{case}");
        }
        let threshold_zero = raw_config(&rlp(0u64), &rlp(0u8), &two_of_two().owners);
        assert_eq!(TxBaseAccountConfig::decode_exact(&threshold_zero), None);
    }

    /// A configuration built in memory (as the precompile does from ABI
    /// arrays) with more owners than the limit is rejected, and weights that
    /// would overflow a 16-bit sum do not panic.
    #[test]
    fn oversized_in_memory_configuration_is_rejected_without_overflow() {
        let owners = (1..=258u16)
            .map(|i| TxBaseAccountOwner {
                owner: Address::left_padding_from(&i.to_be_bytes()),
                weight: u8::MAX,
            })
            .collect::<Vec<_>>();
        let config = TxBaseAccountConfig { owners, ..two_of_two() };
        assert!(!config.is_well_formed());
    }

    /// Only the canonical encoding decodes: no trailing bytes, no leading
    /// zeros, no single byte wrapped in a string header, and no list where a
    /// field is expected.
    #[test]
    fn non_canonical_encodings_are_rejected() {
        let owners = two_of_two().owners;
        let canonical = raw_config(&[0x01], &[0x02], &owners);
        assert_eq!(
            TxBaseAccountConfig::decode_exact(&canonical),
            Some(TxBaseAccountConfig { version: 1, ..two_of_two() })
        );
        for (case, version) in
            [("wrapped single byte", vec![0x81, 0x01]), ("leading zero", vec![0x82, 0x00, 0x01])]
        {
            let encoded = raw_config(&version, &[0x02], &owners);
            assert_eq!(TxBaseAccountConfig::decode_exact(&encoded), None, "{case}");
        }
        let mut trailing = canonical;
        trailing.push(0x00);
        assert_eq!(TxBaseAccountConfig::decode_exact(&trailing), None);

        let pq = pq_filler(PqScheme::Falcon512);
        let mut blob = TxBaseConfigAuth::encode(&two_of_two(), &[&filler(65), &pq]);
        blob.push(0x00);
        assert_eq!(TxBaseConfigAuth::parse(&blob), None, "trailing bytes after the RLP");
    }

    #[test]
    fn signature_count_and_lengths_are_bounded() {
        let k1 = filler(65);
        let falcon = pq_filler(PqScheme::Falcon512);
        let blob = |signatures: &[&[u8]]| TxBaseConfigAuth::encode(&two_of_two(), signatures);
        assert!(TxBaseConfigAuth::parse(&blob(&[k1.as_slice(); 8])).is_some());
        assert_eq!(TxBaseConfigAuth::parse(&blob(&[k1.as_slice(); 9])), None, "9 signatures");
        assert_eq!(TxBaseConfigAuth::parse(&blob(&[])), None, "no signatures");
        assert_eq!(TxBaseConfigAuth::parse(&blob(&[&filler(64)])), None, "64-byte signature");
        assert_eq!(
            TxBaseConfigAuth::parse(&blob(&[&falcon[..falcon.len() - 1]])),
            None,
            "short PQ signature"
        );
        let key_omitted =
            [&falcon[..20], &falcon[20 + PqScheme::Falcon512.public_key_len()..]].concat();
        assert_eq!(key_omitted.len(), 686);
        assert_eq!(
            TxBaseConfigAuth::parse(&blob(&[&k1, &key_omitted])),
            None,
            "an owner's Falcon signature must carry its key"
        );
        let mut k1_blob = TxBaseConstants::K1_AUTHENTICATOR.to_vec();
        k1_blob.extend_from_slice(&blob(&[&k1])[20..]);
        assert_eq!(TxBaseConfigAuth::parse(&k1_blob), None, "other authenticator");
    }
}
