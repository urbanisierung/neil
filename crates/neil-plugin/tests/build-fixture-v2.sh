#!/usr/bin/env bash
# Rebuilds the API v2 test fixture (needs: rustup target add wasm32-wasip2).
# The v1 fixture and the example plugin are built by scripts/build-plugin-fixtures.sh.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cargo build --manifest-path "$here/fixture-src-v2/Cargo.toml" --release --target wasm32-wasip2
cp "$here/fixture-src-v2/target/wasm32-wasip2/release/neil_test_plugin_v2.wasm" "$here/fixtures/test-plugin-v2.wasm"
sha256sum "$here/fixtures/test-plugin-v2.wasm"
