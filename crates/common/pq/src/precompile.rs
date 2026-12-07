use alloy_primitives::{B256, Bytes};

use crate::PqScheme;

impl PqScheme {
    /// Provisional flat gas for the Falcon-512 verify precompile.
    pub const FALCON512_VERIFY_GAS: u64 = 3_000;
    /// Provisional flat gas for the leanSPHINCS verify precompile.
    pub const LEANSPHINCS_VERIFY_GAS: u64 = 6_000;

    /// The identifier used by EVM precompile tables and metering.
    pub const fn verify_precompile_name(self) -> &'static str {
        match self {
            Self::Falcon512 => "FALCON512VERIFY",
            Self::LeanSphincs => "LEANSPHINCSVERIFY",
        }
    }

    /// Gas charged even if the precompile input is invalid.
    pub const fn verify_precompile_gas(self) -> u64 {
        match self {
            Self::Falcon512 => Self::FALCON512_VERIFY_GAS,
            Self::LeanSphincs => Self::LEANSPHINCS_VERIFY_GAS,
        }
    }

    /// Decodes `message || public_key || signature` and returns the EVM success word or no bytes.
    /// Callers must charge [`Self::verify_precompile_gas`] before calling this method.
    pub fn verify_precompile_output(self, input: &[u8]) -> Bytes {
        let Some((message, payload)) = input.split_first_chunk::<32>() else {
            return Bytes::new();
        };
        let Some((public_key, signature)) = payload.split_at_checked(self.public_key_len()) else {
            return Bytes::new();
        };
        if self.verify(public_key, &B256::from(*message), signature) {
            B256::with_last_byte(1).into()
        } else {
            Bytes::new()
        }
    }
}
