# linear - neil connector plugin

Issues assigned to you in Linear, and their state changes, as Feed events. It is a neil plugin API v2 connector (Rust, `wasm32-wasip2`). See
`docs/PLUGINS.md` for the API and the security model.

The plugin never sees your token. It names the secret `linear`; neil adds the header and
makes the request. The token lives in the OS keychain only, never in a file.

## Install

1. Build the component:

   ```sh
   rustup target add wasm32-wasip2
   cargo build --release --target wasm32-wasip2
   cp target/wasm32-wasip2/release/linear.wasm plugin.wasm
   ```

2. Install it (disabled until you grant it):

   ```sh
   neil plugin install .
   ```

3. NOTE: the default neil build loads only precompiled `.cwasm` files. Compile the
   installed plugin with the helper that ships next to `neil`. Run it again after you
   upgrade neil. The plugins directory is `<data_dir>/plugins`.

   ```sh
   neil-plugin-compile <data_dir>/plugins linear
   ```

4. Store the secret (a Linear personal API key; sent as the `Authorization` header with no `Bearer` prefix). neil reads it from stdin or a no-echo prompt:

   ```sh
   neil plugin secret set linear linear
   ```

5. Review what it asks for (hosts, secret) and grant it:

   ```sh
   neil plugin show linear
   neil plugin enable linear --grant-all
   ```

6. Add a subscription to `~/.config/neil/neil.toml` (see `docs/SUBSCRIPTIONS.md`),
   then restart neil:

   ```toml
   [[subscription]]
   id = "linear"
   kind = "plugin"
   plugin = "linear"
   ```

## Events

| Kind | Data |
|---|---|
| `linear.issue_assigned` | `identifier`, `title`, `state`, `url`, `actor` (if known) |
| `linear.issue_state_changed` | the same; `state` is the new state |

The first poll only records the current states. After that, an assigned issue not seen
before is "assigned" and a changed state is "state changed". The cursor is the newest
`updatedAt`. At most 50 issues per poll; the last-seen states (at most 400) are kept in kv.
An issue that was unassigned and later returns is not reported again if it is still in kv.

## Develop

All parsing and mapping is in `src/logic.rs` (plain Rust, canned JSON, no network).

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```
