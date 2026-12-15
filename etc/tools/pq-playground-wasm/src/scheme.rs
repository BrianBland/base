use core::{fmt, str::FromStr};

use base_common_pq::PqScheme;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

use crate::PlaygroundError;

/// A signature scheme the playground can generate keys for: secp256k1 or any scheme of
/// [`PqScheme`]. [`Self::ALL`] enumerates [`PqScheme::ALL`], so the page, the CLI and its runner
/// offer a scheme as soon as the node supports it and it has a [`Self::name`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlaygroundScheme {
    /// secp256k1, the scheme of every existing Ethereum account.
    Secp256k1,
    /// A scheme accepted by Base besides secp256k1.
    Pq(PqScheme),
}

impl PlaygroundScheme {
    /// Every scheme: secp256k1, then [`PqScheme::ALL`] in its order.
    pub const ALL: [Self; 1 + PqScheme::ALL.len()] = {
        let mut all = [Self::Secp256k1; 1 + PqScheme::ALL.len()];
        let mut index = 0;
        while index < PqScheme::ALL.len() {
            all[index + 1] = Self::Pq(PqScheme::ALL[index]);
            index += 1;
        }
        all
    };

    /// Identifier in JSON requests and on the command line.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Secp256k1 => "secp256k1",
            Self::Pq(PqScheme::Falcon512) => "falcon512",
            Self::Pq(PqScheme::LeanSphincs) => "leansphincs",
            Self::Pq(PqScheme::SlhDsaSha2128s) => "slh-dsa-sha2-128s",
            Self::Pq(PqScheme::P521) => "p521",
            Self::Pq(PqScheme::MlDsa44) => "ml-dsa-44",
            Self::Pq(PqScheme::MlDsa65) => "ml-dsa-65",
            Self::Pq(PqScheme::MlDsa87) => "ml-dsa-87",
            Self::Pq(PqScheme::SlhDsaSha2128f) => "slh-dsa-sha2-128f",
            Self::Pq(PqScheme::SlhDsaShake128s) => "slh-dsa-shake-128s",
            Self::Pq(PqScheme::SlhDsaShake128f) => "slh-dsa-shake-128f",
            Self::Pq(PqScheme::Faest128s) => "faest-128s",
            Self::Pq(PqScheme::Faest128f) => "faest-128f",
        }
    }

    /// Name shown to people. A classical scheme other than secp256k1 says so, because the
    /// playground offers it next to the post-quantum ones.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Secp256k1 => "secp256k1",
            Self::Pq(PqScheme::Falcon512) => "Falcon-512",
            Self::Pq(PqScheme::LeanSphincs) => "leanSPHINCS",
            Self::Pq(PqScheme::SlhDsaSha2128s) => "SLH-DSA-SHA2-128s",
            Self::Pq(PqScheme::P521) => "P-521 (classical, not post-quantum)",
            Self::Pq(PqScheme::MlDsa44) => "ML-DSA-44",
            Self::Pq(PqScheme::MlDsa65) => "ML-DSA-65",
            Self::Pq(PqScheme::MlDsa87) => "ML-DSA-87",
            Self::Pq(PqScheme::SlhDsaSha2128f) => "SLH-DSA-SHA2-128f",
            Self::Pq(PqScheme::SlhDsaShake128s) => "SLH-DSA-SHAKE-128s",
            Self::Pq(PqScheme::SlhDsaShake128f) => "SLH-DSA-SHAKE-128f",
            Self::Pq(PqScheme::Faest128s) => "FAEST-128s",
            Self::Pq(PqScheme::Faest128f) => "FAEST-128f",
        }
    }

    /// The node scheme, `None` for secp256k1.
    pub const fn pq(self) -> Option<PqScheme> {
        match self {
            Self::Secp256k1 => None,
            Self::Pq(scheme) => Some(scheme),
        }
    }
}

impl fmt::Display for PlaygroundScheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for PlaygroundScheme {
    type Err = PlaygroundError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|scheme| scheme.name() == name)
            .ok_or_else(|| PlaygroundError::UnknownScheme(name.to_owned()))
    }
}

impl Serialize for PlaygroundScheme {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for PlaygroundScheme {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_node_scheme_has_a_unique_name_that_round_trips() {
        assert_eq!(PlaygroundScheme::ALL.len(), PqScheme::ALL.len() + 1);
        for scheme in PqScheme::ALL {
            assert!(PlaygroundScheme::ALL.contains(&PlaygroundScheme::Pq(scheme)));
        }
        for scheme in PlaygroundScheme::ALL {
            assert_eq!(scheme.name().parse::<PlaygroundScheme>().unwrap(), scheme);
            let json = serde_json::to_string(&scheme).unwrap();
            assert_eq!(serde_json::from_str::<PlaygroundScheme>(&json).unwrap(), scheme);
        }
    }

    #[test]
    fn p521_is_labelled_classical() {
        assert!(PlaygroundScheme::Pq(PqScheme::P521).label().contains("not post-quantum"));
    }

    #[test]
    fn unknown_names_list_the_valid_ones() {
        let error = "shrincs".parse::<PlaygroundScheme>().unwrap_err().to_string();
        assert!(error.contains("shrincs") && error.contains("slh-dsa-sha2-128s"), "{error}");
    }
}
