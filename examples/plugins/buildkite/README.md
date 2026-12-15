# buildkite - neil connector plugin

Finished Buildkite builds (passed or failed) as Feed events. It is a neil plugin API v2 connector (Rust, `wasm32-wasip2`). See
`docs/PLUGINS.md` for the API and the security model.

The plugin never sees your token. It names the secret `buildkite`; neil adds the header and
makes the request. The token lives in the OS keychain only, never in a file.

## Install

1. Build the component:

   ```sh
   rustup target add wasm32-wasip2
   cargo build --release --target wasm32-wasip2
   cp target/wasm32-wasip2/release/buildkite.wasm plugin.wasm
   ```

2. Install it (disabled until you grant it):

   ```sh
   neil plugin install .
   ```

3. NOTE: the default neil build loads only precompiled `.cwasm` files. Compile the
   installed plugin with the helper that ships next to `neil`. Run it again after you
   upgrade neil. The plugins directory is `<data_dir>/plugins`.

   ```sh
   neil-plugin-compile <data_dir>/plugins buildkite
   ```

4. Store the secret (a Buildkite API access token with the `read_builds` scope; sent as `Authorization: Bearer <token>`). neil reads it from stdin or a no-echo prompt:

   ```sh
   neil plugin secret set buildkite buildkite
   ```

5. Review what it asks for (hosts, secret) and grant it:

   ```sh
   neil plugin show buildkite
   neil plugin enable buildkite --grant-all
   ```

6. Add a subscription to `~/.config/neil/neil.toml` (see `docs/SUBSCRIPTIONS.md`),
   then restart neil:

   ```toml
   [[subscription]]
   id = "buildkite"
   kind = "plugin"
   plugin = "buildkite"
   ```

## Events

| Kind | Data |
|---|---|
| `buildkite.run_failed` | `pipeline`, `number`, `branch`, `message`, `url` |
| `buildkite.run_passed` | the same |

The first poll only sets the cursor. After that, builds that finished after the cursor
are reported, oldest first. A canceled or skipped build is ignored. The cursor is the
newest `finished_at`. At most 50 builds per poll, from `GET /v2/builds?finished_from=...`.

## Develop

All parsing and mapping is in `src/logic.rs` (plain Rust, canned JSON, no network).

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```
