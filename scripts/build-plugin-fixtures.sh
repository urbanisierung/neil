#!/usr/bin/env bash
# Rebuilds the plugin host's test fixture component and the example plugin.
# Needs: rustup target add wasm32-wasip2
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
fx="$root/crates/neil-plugin/tests/fixture-src"
cargo build --manifest-path "$fx/Cargo.toml" --release --target wasm32-wasip2
cp "$fx/target/wasm32-wasip2/release/neil_test_plugin.wasm" \
  "$root/crates/neil-plugin/tests/fixtures/test-plugin.wasm"
fx2="$root/crates/neil-plugin/tests/fixture-src-v2"
cargo build --manifest-path "$fx2/Cargo.toml" --release --target wasm32-wasip2
cp "$fx2/target/wasm32-wasip2/release/neil_test_plugin_v2.wasm" \
  "$root/crates/neil-plugin/tests/fixtures/test-plugin-v2.wasm"
ex="$root/examples/plugins/fleet-digest"
if [ -d "$ex" ]; then
  cargo build --manifest-path "$ex/Cargo.toml" --release --target wasm32-wasip2
  cp "$ex/target/wasm32-wasip2/release/fleet_digest.wasm" "$ex/plugin.wasm"
fi
sha256sum "$root/crates/neil-plugin/tests/fixtures/"*.wasm
