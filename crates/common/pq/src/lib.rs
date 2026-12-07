#![doc = include_str!("../README.md")]
#![cfg_attr(not(feature = "std"), no_std)]

mod precompile;

mod scheme;
pub use scheme::PqScheme;

#[cfg(feature = "std")]
mod signer;
#[cfg(feature = "std")]
pub use signer::{PqSigner, ShakeRng};
