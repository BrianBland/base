//! Proves the seed-recovery statement: reads a `StatementInput`, commits its 61-byte public
//! values if the witness satisfies them, and panics (so no proof exists) otherwise.
#![no_main]

use risc0_zkvm::guest::env;
use seedproof_core::{prove_statement, StatementInput};

risc0_zkvm::guest::entry!(main);

fn main() {
    let input: StatementInput = env::read();
    match prove_statement(&input) {
        Ok(public) => env::commit_slice(&public),
        Err(error) => panic!("witness does not satisfy the statement: {error:?}"),
    }
}
