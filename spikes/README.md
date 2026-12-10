# Renderer spikes (native-eval)

Throw-away measurements for "leave Blitz for a lighter stack?". Each directory is a standalone
cargo package (empty `[workspace]`, own `Cargo.lock` seeded from the root one so shared crates keep
the app's pinned versions). Nothing here is part of the app build.

## Workload ("termgrid", `termgrid/`)

A 235x49 terminal on the app's own engine (`neil-vt` over `vendor/vt100`). Every frame it gets
1-3 new lines (so the screen scrolls by >= 1 line) of `ls --color`/compiler-like words with
16-colour, 256-colour and truecolor fg+bg and bold, from a fixed xorshift PRNG: every spike sees
the same bytes. 600 frames, uncapped (each frame requests the next redraw), window 2000x940,
JetBrains Mono 14px, row pitch 19px (the app's `line-height: 1.35`). After the 600th frame the
spike stops drawing and reports idle CPU over 10 s, then exits.

Each spike prints `[name] ...` lines: frame time (mean/p50/p99), named parts, `main_thread_cpu`
(per frame, `/proc/thread-self/schedstat`), process CPU per frame (all threads), peak RSS
(`VmHWM`), `first_frame_ms` (from `SPIKE_T0_NS`, set by `run.sh` just before exec) and
`idle_cpu_pct`.

| Spike | What it is |
|---|---|
| `blitz-term/` | Baseline: the app's path. `neil_vt::render_html` -> `term_rows` (copied from `crates/neil-ui/src/gui/terminal.rs`) -> dioxus rows keyed by content with `dangerous_inner_html` -> Blitz (`DioxusDocument`, stylo/taffy/parley) -> `blitz_paint::paint_scene` -> vendored `anyrender_vello_gpu` (glyph atlas on). Own winit loop instead of blitz-shell so each stage is timed; present mode is the renderer's own `AutoVsync`. |
| `wgpu-grid/` | Hand-rolled alacritty/ghostty design: winit + wgpu, one instanced quad per cell (16 B: col/row, atlas slot, fg, bg), whole cell buffer uploaded per frame, R8 glyph atlas rasterised once with fontdue (ASCII, regular + bold). No shaping, no layout. Present mode Immediate. |
| `vello-rows/` | "Keep Linebender, drop Blitz": one parley `Layout` per row, cached by a hash of the row's cells (a scroll re-shapes only new rows), bg rects + glyph runs drawn through the same vendored `anyrender_vello_gpu` renderer. |
| `egui-grid/` | eframe 0.38 (glow/OpenGL backend, vsync off): one `LayoutJob` per row, egui's galley cache. Frame = start-to-start of `ui`, so it includes tessellation, GL and swap. |

## Run

Needs Xvfb and a software Vulkan driver (`apt-get install mesa-vulkan-drivers libxkbcommon-x11-0`).

```sh
export CARGO_TARGET_DIR=/tmp/target-spikes      # never build into the repo
spikes/run.sh wgpu-grid vello-rows egui-grid blitz-term   # builds (release), runs once each
RUNS=3 NO_BUILD=1 spikes/run.sh blitz-term                 # repeat without rebuilding
```

Release profile = the root one (`opt-level "s"`, fat LTO, 1 CGU, stripped). The first build of
`blitz-term` takes ~6 min on 4 cores; the others reuse most of it.

## Reading the numbers

Under llvmpipe/lavapipe the "GPU" is the CPU: absolute fps and the render/present part say
little about a real GPU. The transferable part is the CPU-side work on the main thread
(grid -> draw data, DOM/style/layout/shaping, scene encode). Software raster runs on Mesa's own
worker threads, so `main_thread_cpu` is mostly the app's cost; for the GL backend (egui) llvmpipe
also does vertex/setup work on the calling thread, so its `main_thread_cpu` is an upper bound.
