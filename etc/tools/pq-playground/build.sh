#!/usr/bin/env bash
# Builds the playground WebAssembly module and copies it with the page into etc/tools/pq-playground/dist.
# Set WASM_TOOLCHAIN to build the module with a rustup toolchain other than the repository's (for example
# `nightly` when the pinned toolchain lacks the wasm32-unknown-unknown target).
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
dist="$here/dist"

cargo ${WASM_TOOLCHAIN:+"+$WASM_TOOLCHAIN"} build --manifest-path "$root/Cargo.toml" \
  -p base-pq-playground-wasm --lib --release --target wasm32-unknown-unknown

target_dir="$(cargo metadata --manifest-path "$root/Cargo.toml" --format-version 1 --no-deps \
  | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"

mkdir -p "$dist"
cp "$here"/static/* "$dist"/
cp "$target_dir/wasm32-unknown-unknown/release/base_pq_playground_wasm.wasm" "$dist/pq_playground.wasm"
echo "built $dist"
