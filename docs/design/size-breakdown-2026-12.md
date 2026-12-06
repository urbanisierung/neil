# Binary size breakdown (2026-12)

Where the bytes of the shipped binary are, and why the view count is not the driver. Companion to
[size-2026-12.md](size-2026-12.md) (the P2 cuts already made: one TLS provider, one reqwest,
GUI dev features off, opt-level "z" for cold crates, axum features). Not repeated here.

Measured at HEAD `1e49d08` (after P2), x86_64 Linux, rustc 1.97.0, `--locked`, release profile of
the CI size budget (`opt "s"`, cold crates `"z"`, fat LTO, cgu 1, `strip = symbols`, `panic = unwind`).

| Build | Features | Size |
|---|---|---:|
| **Shipped GUI** | `--no-default-features --features gui,web,keychain` | **40,640,640 B** (40.6 MB) |
| Shipped GUI since 2026-12-06 | `--no-default-features --features gui,web,keychain,plugins,os-notify` | 44,302,088 B (44.3 MB) |
| Headless | default (`web,os-notify,plugins`) | 18,857,992 B (18.9 MB) |

Method: `size -A` on the stripped build; the same code relinked with `-C strip=none` (54.8 MB;
note `strip` must be overridden through `cargo rustc -- -C strip=none` because the bin crate
override restates it); `nm -S -C --defined-only` summed per leading crate path (29.4 MB of
named symbols). `cargo-bloat` was not used (not installed). Under fat LTO, generic code is
attributed to the instantiating path (`core`, `alloc`, `tokio`, `hashbrown` rows): every group
is a lower bound.

## Sections

| Section | GUI | % | Headless |
|---|---:|---:|---:|
| `.text` | 28.80 MB | 70.9 | 13.03 MB |
| `.rodata` (unicode/ICU, crypto tables, strings) | 3.38 MB | 8.3 | 1.74 MB |
| `.eh_frame` (+`_hdr`) | 3.11 MB (+0.4) | 8.6 | 1.60 MB |
| `.rela.dyn` (PIE relocations) | 1.96 MB | 4.8 | 0.95 MB |
| `.data.rel.ro` | 1.57 MB | 3.9 | 0.63 MB |
| `.gcc_except_table` | 1.32 MB | 3.3 | ~0.6 MB |

No debug info, symbols stripped. Unwind data (`panic = unwind`) is about 4.8 MB of the GUI binary.

## Crates (GUI, % of 29.4 MB named symbols)

| Crate | MB | % | Crate | MB | % |
|---|---:|---:|---|---:|---:|
| core (generics) | 3.43 | 11.7 | blitz_dom | 0.49 | 1.7 |
| neil_ui (views; `Main` alone ~0.43) | 2.78 | 9.4 | wgpu_core | 0.44 | 1.5 |
| style (Stylo CSS) | 2.10 | 7.1 | wayland_client | 0.41 | 1.4 |
| neil (bin: CLI, sources, hub) | 1.68 | 5.7 | zbus (+zvariant 0.16) | 0.37 | 1.3 |
| naga (shader translator) | 0.89 | 3.0 | harfrust (shaping) | 0.37 | 1.2 |
| alloc | 0.84 | 2.9 | taffy (layout) | 0.34 | 1.2 |
| neil_core | 0.74 | 2.5 | wgpu_hal | 0.33 | 1.1 |
| SQLite C | 0.73 | 2.5 | tiny_skia | 0.32 | 1.1 |
| toml (serde instantiations) | 0.68 | 2.3 | usvg (SVG) | 0.29 | 1.0 |
| tokio | 0.58 | 2.0 | rustls | 0.25 | 0.9 |
| std | 0.54 | 1.8 | SQLite FTS (unused) | 0.27 | 0.9 |
| hashbrown | 0.51 | 1.7 | antlr4rust (CEL) | 0.22 | 0.8 |

## Feature groups (GUI)

| Group | MB | % | Main parts |
|---|---:|---:|---|
| Renderer: CSS, layout, paint, text, images, SVG | 7.42 | 25.2 | Stylo 2.1, blitz_dom 0.49, harfrust 0.37, taffy 0.34, tiny_skia 0.32, usvg 0.29 |
| Generics of all groups (core/alloc/std/hashbrown/tokio) | 6.23 | 21.2 | not attributable |
| neil views and app | 5.02 | 17.0 | neil_ui 2.78, neil 1.68, orchestrator 0.23, workflow 0.20 |
| Config, rules, CLI, serde, regex | 2.98 | 10.1 | neil_core 0.74, toml 0.68, regex 0.3, CEL 0.37 |
| GPU | 1.99 | 6.8 | naga 0.89, wgpu_core 0.44, wgpu_hal 0.33 |
| Windowing, D-Bus | 1.98 | 6.7 | wayland 0.41, zbus 0.37, x11 0.27, wayland-winit 0.21, zvariant 0.16 |
| Storage (bundled SQLite) | 1.34 | 4.5 | SQLite 0.73, FTS 0.27, neil_storage 0.17 |
| TLS / HTTP (ring only) | 1.26 | 4.3 | rustls 0.25, ring tables 0.3+, reqwest 0.08, axum 0.07 |
| Terminal (vt100, pty) | 0.18 | 0.6 | |
| Plugins | 0.09 | 0.3 | wasmtime is **not** in the shipped build (`plugins` off) |
| other | 0.94 | 3.2 | jiff, webbrowser, zip, infer |

GitHub, Slack and Anu clients are tens of KB each. Embedded data is about 0.2 MB (CSS 76 KB,
JSON schema 94 KB, agent guide, migrations, one 2.8 KB PNG, one key); no fonts, images or wasm
are embedded (fonts come from the system).

## Why few views still means 40 MB

All screens are `neil_ui` + the bin crate: about 15 % of the file; adding a view costs KB. About
**14 MB** is the engine under them: `dioxus-native`/Blitz is a small browser (Stylo CSS engine,
layout, shaping, SVG, image decoders, vello+wgpu+naga GPU renderer, winit/Wayland/X11). A further
5 MB is unwind tables, 2 MB relocations, 1.3 MB SQLite, 1.3 MB TLS. Headless (no engine) is 18.9 MB:
the rest is neil itself plus shared plumbing.

## Remaining cut candidates

(m) measured, (e) estimated. Risk L/M/H.

| # | Candidate | Saves | Risk |
|---|---|---:|---|
| 1 | `panic = "abort"` | (m, on pre-P2 headless) 19.95 to 17.74 MB, -11 %; about 4.5 MB GUI (e) | H: `neil-rules` `catch_unwind` around CEL, `Drop` kills helpers and joins threads. Move CEL behind a guard first. |
| 2 | `-Wl,-z,pack-relative-relocs` | about 1.7 MB GUI (e) | M: needs glibc 2.36+ at run time |
| 3 | Drop SQLite FTS3/FTS5 (unused): own build flags or patched libsqlite3-sys | 0.3 MB | M |
| 4 | zbus/zvariant from `keyring` and `notify-rust`: one D-Bus stack or feature trim | 0.2 to 0.4 MB (e) | M: check which crate pulls what |
| 5 | `-Wl,--icf=all` (rust-lld) | (m, pre-P2 headless) -0.16 MB; about 0.4 MB GUI (e); `--icf=safe` folds nothing | L-M: lld only |
| 6 | Per-frame crates (Stylo, blitz, vello) to "z" | up to 1.5 MB | M: no bench, runs every frame (size-2026-12.md row 5) |
| 7 | CEL parser (antlr4rust) replaced by a smaller one | 0.4 MB | H |
| 8 | X11-only or Wayland-only artifact | 0.5 to 0.7 MB | H |

## Done in this change

No code. Every remaining candidate with a real gain changes behaviour or platform support, or
needs perf work first. P2 already took the safe ones.

## Reproduce

```
cargo build --release --locked -p neil-desktop --no-default-features --features gui,web,keychain
size -A target/release/neil
cargo rustc --release --locked -p neil-desktop --bin neil --no-default-features \
  --features gui,web,keychain --target-dir /tmp/sym -- -C strip=none
nm -S -C --defined-only /tmp/sym/release/neil   # sum sizes by leading crate path
```
