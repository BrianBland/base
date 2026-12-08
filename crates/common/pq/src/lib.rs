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
pub use epoch_signer::{CertifiedEpoch, EpochSignerError, RotatingEpochSigner};

#[cfg(feature = "std")]
mod signer;
#[cfg(feature = "std")]
pub use signer::{PqSigner, ShakeRng};
