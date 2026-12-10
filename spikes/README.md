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

## Round 2: hybrid (`hybrid-grid/`): terminal as a Blitz custom widget

Blitz 0.3.0-beta.6 already has the hook. `blitz_dom::Widget` (feature `custom-widget`, which the
app already builds via dioxus-native) is attached with `object { data: CustomWidgetAttr::new(w) }`.
In `can_create_surfaces` the widget gets the vello renderer's `wgpu_context::DeviceHandle` and
registers its own `wgpu::Texture` (`try_register_custom_resource` -> `ResourceId`). In `paint`
it returns a Scene with one `Paint::Resource` rect. No Blitz patch.

`hybrid-grid` = Blitz chrome (top bar, 40-row list, 30-line pane; `src/chrome.rs`, 2720x1000) +
the terminal widget. `HYBRID=grid` (default): wgpu-grid's renderer (`src/grid.rs`) draws into a
texture on vello's device. `HYBRID=parley`: models S22's widget, cached parley glyph runs
(one per colour per row) painted into the widget scene (`src/rows.rs`, from vello-rows).
Knobs: `CHROME=0`, `WORKLOAD=typing` (1 cell/frame, termgrid `step_typing`), `DAMAGE=1` (dirty
rows only), `GATE=1` (no vdom poll/resolve on terminal frames), `CACHE=1` (chrome recorded once
as an `anyrender::Scene` and replayed), `SPIKE_RETAINED=1` (patched renderer: terminal frames
skip Blitz paint and vello, draw the grid into the retained frame and present), `SHOT=file.png`.
The renderer is a copy of `vendor/anyrender_vello_gpu` (`anyrender_vello_gpu_timed/`, 40-line diff:
thread-CPU marks + `render_retained`). Part times use `CLOCK_THREAD_CPUTIME_ID`. `blitz-term`
takes the same chrome with `CHROME=1`, and `wgpu-grid` takes `DAMAGE=1` / `WORKLOAD=typing`.
Defaults unchanged.

```sh
SCREEN=2800x1100x24 RUNS=2 spikes/run.sh hybrid-grid          # chrome needs a bigger Xvfb screen
SCREEN=2800x1100x24 CHROME=1 NO_BUILD=1 spikes/run.sh blitz-term
SCREEN=2800x1100x24 HYBRID=parley NO_BUILD=1 spikes/run.sh hybrid-grid
```

Main-thread CPU ms/frame, 235x49 flood, same chrome, llvmpipe (2026-12-10):

| | total | terminal | style/layout | blitz-paint encode | vello render | present+wait |
|---|---:|---:|---:|---:|---:|---:|
| blitz-term (DOM rows) | 11.5-12.2 | 1.3 (html+vdom) | 1.0 | 7.8-8.2 | 2.9-3.1 (incl. present) | |
| hybrid, parley-run widget (S22 model) | 12.1-12.2 | 1.05 + 0.89 paint | 0.1 | 7.9 | 1.6 | 0.25 |
| **hybrid, wgpu-grid widget** | **3.8-4.1** | 0.56 | 0.13 | 2.1 (chrome) | 0.83 | 0.29 |
| hybrid grid, GATE+CACHE (replayed Scene) | 4.7-5.1 | | 0 | 2.7-2.9 replay | 1.0-1.15 | |
| **hybrid grid, SPIKE_RETAINED** | **0.97-1.00** | 0.38 | 0 | 0 | 0 | 0.4 |

Typing (1 cell/frame): blitz-term 11.05; hybrid grid 4.14; hybrid parley 12.1; hybrid grid
RETAINED+DAMAGE 0.75-0.88; wgpu-grid 0.67 (full upload) / 0.61 (DAMAGE).
Binary: grid renderer +58,560 B; dropping the HTML parser (only the DOM terminal needs it) -852,160 B
in the spike. Reading: the wgpu grid beats the parley-run widget by ~8 ms (3x) even with the full
window repaint. The rest is the chrome's per-frame vello encode. Caching the scene does not help,
but a retained frame does. Full write-up: round-2 hybrid report (coordinator).

### P0.3: S22's real widget in the harness (`HYBRID=s22`)

`hybrid-grid` runs S22's real terminal widget (`crates/neil-ui/src/gui/term_paint.rs`,
`Surface`) behind the same seam as the grid and the model (`src/s22.rs`): `TermWidget` hands
`can_create_surfaces`, `requires_redraw` and `paint` to it as Blitz does, and each frame
gives it a fresh `neil_vt::grid::grid_trimmed` of the screen, as the app's live reads do
(timed as `s22_update`; its paint as `widget_paint`). The file is copied byte-equal, never
edited, and not committed: `src/s22stub/` stands in for the two neil-ui modules it calls
(`crate::perf`, `crate::search`), `s22shim/` for the `dioxus_native` names it uses.

```sh
spikes/hybrid-grid/fetch-s22.sh                     # copies term_paint.rs from origin/stage/term-paint
SCREEN=2800x1100x24 RUNS=3 HYBRID=s22 spikes/run.sh hybrid-grid
SCREEN=2800x1100x24 RUNS=3 HYBRID=s22 WORKLOAD=typing NO_BUILD=1 spikes/run.sh hybrid-grid
SCREEN=2800x1100x24 RUNS=3 NO_BUILD=1 spikes/run.sh hybrid-grid   # G, same build
```

Feature `s22` is on by default; without the copied file the build fails at `src/s22.rs`.
`--no-default-features --features grid,parley-widget,html` builds the seam with the parley
model instead (`s22=model` in the first-frame line). The plan's P0.3 threshold compares
`HYBRID=s22` with `HYBRID=grid` (main-thread ms/frame, mean of 3 runs, flood and typing).

Result (2026-12-10, llvmpipe, 2720x1000 chrome, 3 runs each; raw lines in
`hybrid-grid/results-p03-s22-llvmpipe.txt`). Main-thread CPU ms/frame
(`main_thread_cpu_exact`), mean of the 3 run means (range):

| S22 at | workload | S22 real widget | grid widget | S22 / grid | S22 - grid |
|---|---|---:|---:|---:|---:|
| `06b59ec` (parley) | flood | 9.12 (8.80-9.35) | 3.26 (3.16-3.34) | 2.80x | 5.86 ms |
| `06b59ec` (parley) | typing | 9.49 (8.98-10.21) | 2.81 (2.79-2.84) | 3.38x | 6.68 ms |
| `c2097b9` (fontique+skrifa) | flood | 8.28 (7.78-8.56) | 2.69 (2.68-2.71) | 3.08x | 5.59 ms |
| `c2097b9` (fontique+skrifa) | typing | 7.72 (7.57-7.90) | 2.56 (2.48-2.67) | 3.02x | 5.16 ms |

S22 parts per frame at `c2097b9`: `s22_update` (grid copy) 0.63-0.70, `widget_paint` (scene
build) 1.40-1.63; the rest is the chrome's Blitz paint encode and vello. Process CPU (incl.
software raster) is lower for S22 (83-96 vs 118-129 ms/frame): on llvmpipe the grid's texture
path costs more raster, as round 2 found. **P0.3 verdict: go to P2** (both workloads >= 2.0x
and >= 3.0 ms, at both S22 commits). The harness hands S22's widget a new grid every frame, so
its cached-scene path (unchanged generation) is not exercised; a real idle-cursor frame is
cheaper.
