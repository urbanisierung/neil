# fleet-digest — example neil plugin

Rust → `wasm32-wasip2` component. See `docs/PLUGINS.md` for the API and the security model.

```sh
rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/fleet_digest.wasm plugin.wasm

neil plugin install .                      # copies plugin.toml + plugin.wasm, disabled
neil plugin enable fleet-digest --grant-all  # or --grant events,read-fleet,...
neil plugin list
```

Then restart neil: the palette shows **Fleet digest (sessions by light)**.
