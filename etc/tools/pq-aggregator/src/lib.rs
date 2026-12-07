#![doc = include_str!("../README.md")]

mod rpc;
pub use rpc::{BlockHeader, BlockId, Rpc};

mod window;
pub use window::{Batch, Leaf, Prover, Window, Witness};

mod run;
pub use run::{Run, Summary};

#[cfg(test)]
#[global_allocator]
static ALLOCATOR: allocator::Jemalloc = allocator::Jemalloc;
