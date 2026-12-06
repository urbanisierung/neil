# Local patch to blitz-net 0.3.0-beta.6

Upstream: https://github.com/dioxuslabs/blitz (`packages/blitz-net`, MIT OR Apache-2.0).
Pulled in by `dioxus-native` (feature `net`): the GUI loads `file://` and `data:` images
through it.

Single change: TLS crypto provider. Upstream turns on reqwest's `rustls` feature, which is
rustls on **aws-lc-rs**. neil's own HTTP clients (reqwest 0.12, `rustls-tls`) use **ring**, so
the GUI binary carried both crypto libraries. Here:

- `Cargo.toml`: reqwest `rustls-no-provider` instead of `rustls`; a direct `rustls` dependency
  with only `ring` + `std`.
- `src/lib.rs` `Provider::new`: installs the ring provider as the process default before the
  client is built (no-op when a default is already set). reqwest then uses it.

Certificate checks are unchanged (rustls with the platform verifier, as upstream). Saving:
docs/design/size-2026-12.md. Drop this copy and the `[patch.crates-io]` entry once upstream
lets the provider be chosen by feature.
