#![doc = include_str!("../README.md")]
#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

mod precompile;

mod scheme;
pub use scheme::PqScheme;

mod registry;
pub use registry::PqKeyRegistry;

mod epoch;
pub use epoch::{EpochCertificate, EpochDecodeError, EpochSignature, EpochXmss};

#[cfg(all(feature = "std", not(target_family = "wasm")))]
mod epoch_signer;
#[cfg(all(feature = "std", not(target_family = "wasm")))]
pub use epoch_signer::{CertifiedEpoch, EpochBuilder, EpochSignerError, RotatingEpochSigner};

#[cfg(all(feature = "std", not(target_family = "wasm")))]
mod peer_identity;
#[cfg(all(feature = "std", not(target_family = "wasm")))]
pub use peer_identity::{PqLeafRateLimit, PqPeerBundle, PqPeerIdentity};

#[cfg(all(feature = "std", not(target_family = "wasm")))]
mod transport;
#[cfg(all(feature = "std", not(target_family = "wasm")))]
pub use transport::{
    MlKem768, MlKem768DecapsulationKey, PqDirectionKeyLen, PqFrameCipher, PqFrameError,
};

#[cfg(feature = "std")]
mod signer;
#[cfg(feature = "std")]
pub use signer::{PqSigner, ShakeRng};
