# listscroll spikes (native-eval, round 2)

Second decisive benchmark: a list of 2,000 sessions scrolling. Standalone packages (empty
`[workspace]`, own `Cargo.lock` seeded from the round-1 spike each mirrors); nothing here is part
of the app build. Measurement helpers (`Stats`, `timed`, `first_frame`, `thread_cpu`) come from
`../termgrid`, so the numbers mean what they mean in round 1.

## Workload (`listdata/`)

2,000 deterministic session rows (xorshift, fixed seed) shaped like the plain session row of the
sessions lens (`LensLine` in `crates/neil-ui/src/gui/lens.rs`): state mark (5 shapes/colours as
`.lm.m-*`), title (Inter 12 px, semibold when selected), repo (110 px), branch (JetBrains Mono
11 px, 190 px), PR badge (pill), reason (150 px), unread dot, age (mono, right-aligned 72 px),
selected-row background + 3 px accent left border. Window 1600x1000, a 36 px head bar, rows 28 px.

600 frames, uncapped: frames 0-499 scroll from the top to the bottom at constant speed (~110 px,
~3.9 rows per frame); frames 500-599 move the selection up one row per frame from the last row,
the window following (keep in view). Windowing is the same neutral function for all three
(`listdata::window`: first row, row count, pixel offset), as the app windows in neutral code
(`view::lens_window`). The selection is set from the schedule; no key events are synthesised.

| Spike | What it is |
|---|---|
| `blitz-list/` | The app's path: dioxus rsx rows (`div.lrow` role=option, aria-label/selected, one span per cell, no inner-HTML strings) keyed by session id, only the window in the DOM, pixel offset as the first row's negative margin, the lens CSS rules -> Blitz (stylo/taffy/parley) -> `blitz_paint` -> vendored `anyrender_vello_gpu`. Own winit loop, no blitz-shell (no AccessKit, no event dispatch). |
| `egui-list/` | eframe 0.38 (glow, vsync off). `ScrollArea::show_rows` (egui's virtualisation) with the offset forced from the schedule; per row one `allocate_exact_size(.., Sense::click())` + painter shapes + `painter.text` (galley cache). |
| `wgpu-list/` | Hand-rolled: wgpu-grid's instanced-quad design generalised to free rects (48 B instance: rect, atlas uv or solid, colour, radius, ring; SDF rounded rects in the shader), alpha blended. Proportional text by fontdue advance widths, glyphs rasterised lazily into a shelf-packed R8 atlas (re-uploaded when it grows). No shaping. |

Why fontdue and not cosmic-text/glyphon/parley for `wgpu-list`: the row strings are short Latin
UI text in three faces, so advance-width layout + a glyph atlas is the cheapest extension of
wgpu-grid and shows the floor. It is not product-ready: no shaping (ligatures, GPOS kerning:
fontdue reads only the `kern` table), no font fallback (emoji, CJK), no bidi. A product build
would put parley (already in the tree via Blitz) or cosmic-text in front of the atlas and cache a
layout per row string; that cost is not measured here.

## Run

```sh
export CARGO_TARGET_DIR=/tmp/target-spikes      # never build into the repo
spikes/listscroll/run.sh wgpu-list egui-list blitz-list
RUNS=3 NO_BUILD=1 SHOTS=/tmp spikes/listscroll/run.sh blitz-list   # repeat, screenshot of the last frame
```

Own Xvfb on `:95` (override with `DISP`). Release profile as round 1 (`opt-level "s"`, fat LTO,
1 CGU, stripped). Output lines as round 1: frame time, named parts, `main_thread_cpu`,
process CPU per frame, `peak_rss_kb`, `first_frame_ms`. No idle phase.

Under llvmpipe/lavapipe the frame time and the render/present parts measure the software
rasteriser; what transfers to a real GPU is the main-thread CPU work (row build, style/layout/
shaping, scene encode or quad build).
