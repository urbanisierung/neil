# Binary size breakdown (2026-12)

Why is `neil` big? Measured, not guessed. Release profile of the CI size budget
(`opt-level "s"`, fat LTO, cgu 1, `strip = symbols`, `panic = unwind`; hot crates at opt 3),
rustc 1.97.0, x86_64 Linux, `--locked`.

| Build | Command | Size |
|---|---|---|
| GUI | `cargo build --release -p neil-desktop --features gui` (default `web,os-notify,plugins` + `gui`) | **47.3 MB** (47,303,824 B) |
| Headless | `cargo build --release -p neil-desktop` | **19.9 MB** (19,946,632 B) |

The GUI costs about **27.4 MB** over headless. The figure quoted earlier (40.7 MB) is another
feature set or target; this document uses the numbers above. Budgets are 60 MB (`release-build.yml`,
`perf.yml`) and +3 % head vs base headless (`bench.yml`).

## Method

1. Stripped build: section sizes with `size -A`.
2. Same build with `CARGO_PROFILE_RELEASE_STRIP=none` (identical code, 62.3 MB with symbols):
   `nm -S -C --defined-only`, summed per leading crate path (script in the PR notes, 35.4 MB of
   named symbols = all of `.text`, `.rodata` tables and `.data.rel.ro` that carry symbols).
3. `cargo tree -d`, `cargo tree -i` for who pulls what; `include_*!` grep for embedded data.

Caveat: with fat LTO, generic code is attributed to the crate that holds the *instantiation's
leading path*. `core`/`alloc`/`hashbrown`/`tokio` rows (20 %) are monomorphized generics spilled
from every other crate, so each feature group below is a lower bound. `cargo-bloat` was not
installed (no unvetted installs); `nm` gives the same data.

## Sections (GUI, stripped)

| Section | Bytes | % | What |
|---|---:|---:|---|
| `.text` | 34,120,572 | 72.1 | code |
| `.rodata` | 3,953,344 | 8.4 | tables: ICU/unicode data, crypto tables, brotli dictionary, strings |
| `.eh_frame` + `_hdr` | 3,665,640 | 7.7 | unwind tables (`panic = unwind`) |
| `.rela.dyn` | 2,252,808 | 4.8 | PIE relative relocations (RELR would pack them) |
| `.data.rel.ro` | 1,750,568 | 3.7 | vtables, relocated statics |
| `.gcc_except_table` | 1,490,856 | 3.2 | landing pads (`panic = unwind`) |
| rest (`.data`, `.bss`, `.got`, dyn*) | ~0.1 MB | 0.2 | |

Headless: `.text` 14.4 MB, `.rodata` 1.7, `.eh_frame`+hdr 1.5, `.rela.dyn` 0.94, `.gcc_except_table` 0.63.
Debug info: none (`debug = 0`), symbols stripped. Nothing to strip further.

## Crates (GUI, named symbols, 35.4 MB = 100 %)

| Crate | Bytes | % |
|---|---:|---:|
| core (generics) | 3.81 M | 10.8 |
| neil_ui (views, `Main` component alone 436 KB) | 2.71 M | 7.7 |
| style (Stylo CSS engine) | 2.31 M | 6.5 |
| neil (app crate: CLI, sources, hub) | 2.04 M | 5.8 |
| wasmtime | 1.16 M | 3.3 |
| alloc | 1.00 M | 2.8 |
| naga | 0.92 M | 2.6 |
| zbus (two versions: 5.19 via rfd/ashpd, 6.6 via notify-rust) | 0.83 M | 2.3 |
| tokio | 0.77 M | 2.2 |
| toml (serde instantiations for config) | 0.76 M | 2.1 |
| SQLite C (amalgamation) | 0.73 M | 2.1 |
| neil_core | 0.70 M | 2.0 |
| std | 0.63 M | 1.8 |
| hashbrown | 0.59 M | 1.7 |
| aws-lc C/asm | 0.55 M | 1.6 |
| blitz_dom | 0.50 M | 1.4 |
| wgpu_core | 0.47 M | 1.3 |
| wayland_client | 0.40 M | 1.1 |
| harfrust (shaping) | 0.37 M | 1.0 |
| regex_automata | 0.36 M | 1.0 |
| wgpu_hal | 0.35 M | 1.0 |
| taffy (layout) | 0.34 M | 1.0 |
| tiny_skia | 0.33 M | 0.9 |
| rustls | 0.30 M | 0.8 |
| usvg (SVG) | 0.30 M | 0.8 |
| winit_x11 / winit_wayland | 0.29 / 0.22 M | 0.8 / 0.6 |
| read_fonts + skrifa | 0.27 + 0.21 M | 0.8 + 0.6 |
| SQLite FTS (compiled in, unused) | 0.27 M | 0.8 |
| dioxus_vdom | 0.26 M | 0.7 |
| wasmtime_wasi | 0.25 M | 0.7 |
| antlr4rust + cel_parser (CEL) | 0.24 + 0.14 M | 0.7 + 0.4 |
| neil_orchestrator / neil_workflow | 0.24 / 0.23 M | 0.7 / 0.7 |
| ring (C/asm tables) | ~0.5 M | 1.4 |
| brotli_decompressor (via wuff, WOFF2) | 0.17 M | 0.5 (+ 123 KB dictionary) |
| clap_builder | 0.17 M | 0.5 |

Biggest single items: `neil_ui::gui::app::Main` 436 KB, its closures 178 KB + 83 KB,
`ecp_nistz256_precomputed` 152 KB, brotli dictionary 123 KB, `Cmd::augment_subcommands` 92 KB.

## By feature group

| Group | Bytes | % of named | Main parts |
|---|---:|---:|---|
| Renderer: CSS, layout, paint, text, images, SVG | 7.95 M | 22.5 | Stylo 2.3, blitz_dom 0.5, harfrust 0.37, taffy 0.34, tiny_skia 0.33, usvg 0.3, vello, parley, ICU, png/jpeg/webp/gif |
| core/alloc/std/hashbrown/tokio (generics of all groups) | 7.13 M | 20.2 | not attributable |
| neil app + views | 5.39 M | 15.2 | neil_ui 2.7, neil 2.0, orchestrator 0.24, workflow 0.23 |
| Config, rules, CLI, serde, regex | 3.22 M | 9.1 | toml 0.76, neil_core 0.70, regex 0.5, CEL 0.4, clap 0.17, serde_json 0.16 |
| Windowing, D-Bus, dialogs | 2.65 M | 7.5 | zbus x2 0.83 + zvariant 0.21, wayland 0.4+0.22, x11 0.29 |
| Net / TLS / HTTP | 2.47 M | 7.0 | aws-lc 0.55 + 0.4 asm, ring ~0.5, rustls 0.3, reqwest x2, hyper |
| GPU | 2.06 M | 5.8 | naga 0.92, wgpu_core 0.47, wgpu_hal 0.35, wgpu 0.15 |
| Plugins (wasm runtime, no Cranelift) | 1.98 M | 5.6 | wasmtime 1.16, wasi 0.25, environ 0.09, neil_plugin 0.13 |
| Storage (SQLite bundled) | 1.40 M | 4.0 | SQLite C 0.73, FTS 0.27, neil_storage 0.18 |
| Terminal (vt100, pty, neil_vt/backend) | 0.20 M | 0.6 | |
| other small | 0.95 M | 2.7 | |

GitHub, Slack and Anu clients are thin (`neil_github`, `neil_anu`, `neil_subscribe` are tens of KB
each; they ride on the shared reqwest/rustls). Terminal is tiny. Embedded data is tiny too:
CSS 76 KB, JSON schema 94 KB, agent guide 8 KB, migrations, one 2.8 KB PNG, one key. **No fonts,
no images, no wasm are embedded** (fonts come from the system via fontconfig).

## Why the number of views is not the driver

All screens together are `neil_ui` (2.7 MB) plus the app crate (2.0 MB): about 13 % of the file.
The other 87 % is the engine under them. `neil-ui` renders with **Dioxus-native / Blitz**, which is a
small web browser: Stylo (Firefox CSS engine), layout, text shaping, SVG, image decoders, a
GPU renderer (vello + wgpu + naga shader translator) and window system glue (winit, Wayland, X11,
D-Bus). Adding a view costs kilobytes; having the engine costs about 14 MB. On top of that, every
binary carries a TLS stack (twice: two reqwest versions, two crypto providers), bundled SQLite,
a wasm runtime, and 5 MB of unwind tables. Headless drops the GUI and still weighs 19.9 MB for
those shared pieces.

## Cut candidates

Savings measured where marked (m), else estimated (e). Risk: L low, M medium, H high.

| # | Candidate | Saves | Risk | Notes |
|---|---|---:|---|---|
| 1 | `panic = "abort"` | **2.2 MB headless (m: 19.95 -> 17.74), about 5 MB GUI (e)** | H | Blocked: `neil-rules` uses `catch_unwind` around CEL, `Drop` kills helpers and joins plugin threads. Needs CEL in a guarded helper first (BENCHMARKS.md). |
| 2 | One TLS provider: move our reqwest 0.12 (ring, webpki-roots) to 0.13 (aws-lc, platform verifier) | 0.5 to 0.8 MB (e) | M | Removes ring + a reqwest/hyper copy. Changes root store (bundled to OS), so behavior changes. |
| 3 | Dedup rfd/zbus: neil-ui rfd 0.15 to 0.17 (already in tree via blitz-shell) | 0.4 to 0.6 MB (e) | M | rfd 0.17 reaches the portal with dlopen `libdbus` instead of zbus; check dialogs on a real desktop. |
| 4 | Link-time identical code folding (`-Wl,--icf=all`, rust-lld) | 0.16 MB headless (m: 19.95 -> 19.79), about 0.4 MB GUI (e) | L-M | `--icf=safe` folded nothing. Needs a `.cargo/config` for all release targets (lld only on Linux). |
| 5 | Pack relative relocs (`-z pack-relative-relocs`) | about 2 MB GUI (e) | M | Needs glibc 2.36+ at run time; breaks older distros. |
| 6 | Hot crates opt 3 to "s": `neil-ui`, regex family, `neil-core`, storage | 0.5 to 1.2 MB (e) | M | Perf budgets were set on purpose; re-run `budgets` benches first. |
| 7 | Drop SQLite FTS3/FTS5, JSON etc. (custom `LIBSQLITE3_FLAGS` cannot remove defaults; needs own build.rs or patched libsqlite3-sys) | 0.3 MB | M | FTS is unused by neil. |
| 8 | Plugins opt-in at build time (`--no-default-features` without `plugins`) | 2.0 MB | H | Removes a shipped feature; ship a second "lite" artifact instead. |
| 9 | Drop WOFF2 (wuff + brotli) in Blitz | 0.3 MB | M | Upstream feature, fork needed. |
| 10 | Window-system backends: X11 or Wayland only per artifact | 0.5 to 0.8 MB | H | Breaks half of Linux users. |
| 11 | CEL (antlr4rust) replaced by a smaller parser | 0.4 MB | H | Large rewrite. |
| 12 | UPX or similar packing | 40 to 50 % | M | Slower start, AV false positives, memory not shared. Not recommended. |

## Done in this change

Nothing in code. Every candidate with a measurable gain either changes behavior (root store,
dialog backend, platform support, a shipped feature) or needs a perf re-baseline, and the
trivial feature trims were already done (`default-features = false` on wasmtime, image, wgpu,
rfd, notify; no Cranelift; no debug info; symbols stripped). Candidate 1 is the single large
win and is queued behind moving CEL into a guarded helper.

## Reproduce

```
cargo build --release --locked -p neil-desktop --features gui
size -A target/release/neil
CARGO_PROFILE_RELEASE_STRIP=none cargo build --release --locked -p neil-desktop --features gui \
  --target-dir /tmp/sym
nm -S -C --defined-only /tmp/sym/release/neil   # sum sizes by leading crate path
```
