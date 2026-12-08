#![doc = include_str!("../README.md")]
#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

mod precompile;

mod scheme;
pub use scheme::PqScheme;

mod registry;
pub use registry::PqKeyRegistry;

#[cfg(feature = "std")]
mod signer;
#[cfg(feature = "std")]
pub use signer::{PqSigner, ShakeRng};
