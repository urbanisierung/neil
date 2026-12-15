> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# Native stack study, round 1 of 3 (2026-12-10)

Question: would a fully native Rust UI with no frontend library (or a much lighter one) be much
faster than dioxus-native/Blitz, above all for the embedded terminal (user finds it far slower
than ghostty)? Stay on Blitz if that is best; switch if another approach gives a big gain.
Round 1 is a study: inventory, survey, first numbers, provisional direction, open questions.
**It does not decide.**

Origin tags: **[M]** measured this round (`spikes/`, Xvfb + llvmpipe, section 5); **[S22]** relayed
from the S22 session by the coordinator, not re-measured; **[R]** repo docs/code; **[W]** web source
(section 8); **[U]** survey claim without primary source; **[E]** estimate, not measured.

## 1. TL;DR

- Terminal cost on Blitz is paint, not DOM: 9.6 ms main-thread CPU/frame; encode 6.3 + vello 2.6, DOM ~1.7 [M].
- Hand-rolled wgpu cell grid (instanced quads, atlas): 0.77 ms, ~12x less [M]. egui 5.0 (upper bound), parley+vello 6.4 [M].
- Blitz repaints the whole window every frame, no damage regions [R][S22].
- S22: ~50 ms software-GPU per full-window frame; PTY->paint p50 135 / p95 160 ms [S22].
- Binary: blitz-term 16.36 MB, wgpu-grid 6.36 MB, egui-grid 4.91 MB [M]; app 47,922,568 B vs gate 48,758,784 B [R].
- The gain comes from the cell-grid design: dropping Blitz but keeping vello saves only 33 % [M].
- Provisional: keep Blitz, test a wgpu cell grid inside the Blitz window (feasibility unverified).
- Fallback if that fails or the window repaint dominates: full switch (hand-rolled winit+wgpu, or egui).

## 2. What the UI really needs

Source: inventory of HEAD bf96293 (`stage/native-eval`) [R].

| Area | LOC | Toolkit coupling |
|---|---:|---|
| `crates/neil-ui/src/gui/` (feature `gui`) | 16,924 (35 files) | Dioxus/Blitz-specific (202 `rsx!`, 76 `#[component]`, 119 hook calls) |
| `crates/neil-ui/src/stage/`, `views/`, `view.rs`, `keymap.rs`, `termkeys.rs`, `lineedit/`, ... | ~90k | neutral (no dioxus import) |
| `crates/neil-vt` | 3,595 (+ vendor/vt100 5,124) | neutral, but emits HTML |
| `crates/neil-ui/assets/neil.css` | 1,136 lines | Stylo CSS dialect; rewritten in any non-CSS stack |
| `apps/neil-desktop` | 44k | no dioxus; calls `neil_ui::gui::launch` |

Rewrite scope on a toolkit change: gui/ + CSS ~17-18k lines, ~16 % of neil-ui src [R]. Logic
already goes to view-model structs (`*Vm`); gui/ maps VM -> elements. Caveat: "neutral" code
emits HTML strings (`render_html_trimmed`, `fleet_html`, `render_html`) and CSS class names in
VM fields, so a non-DOM stack needs adapters there (number of such fields: not counted).

| Need | Today | Toolkit-bound? |
|---|---|---|
| Layout | 32 px Line bar + Stage with 1-3 panes by width class; flex/grid CSS | yes (CSS); class math is neutral (`stage/fit.rs`) |
| Lists (lenses) | sessions/queue/PRs/feed/...; hand virtualization in neutral code (`view::lens_window`); 2,000-session fleet supported | no list widget used; neutral math |
| Terminal | PTY -> VtEngine -> HTML rows -> `dangerous_inner_html` per keyed row | yes; the hot path |
| Palette, menus, help sheet | divs drawn by `stage_layers.rs` | yes (plain divs) |
| Text input | no native inputs; own editor `lineedit/` (850 LOC) rendered as spans; clipboard via wl-copy/xclip/pbcopy | rendering only; **no IME/preedit at all today** |
| Keyboard | window hook before Blitz -> `keymap::chord_from_event`; blitz-shell patched to handle no key | small residual (Tab focus, Ctrl+C copy in blitz-dom) |
| Scrolling | CSS overflow (145 hits in CSS) + neutral paging | yes |
| Charts | hand-built inline SVG (`gui/chart.rs` 204) | needs path drawing |
| Theming | CSS custom properties `--cv-*`, dark/light; neutral WCAG checks | yes (CSS vars) |
| Fonts | system fonts; parley/fontique/harfrust inside Blitz | yes |
| A11y | dioxus-native `accessibility` (AccessKit, AT-SPI); tree tested in `gui/roles_tests.rs` | strong tie; screen readers are a requirement (`size-2026-12.md:152`) |
| Screenshot tests | `scripts/ui-shots.sh` (Xvfb + xdotool, 168 PNGs, pixel budget 9000 px; not in CI) | harness neutral; baselines are Blitz+vello+lavapipe output |
| Platforms | x86_64/aarch64 Linux, aarch64 (+x86_64) macOS, x86_64 Windows | perf measured on Linux/Xvfb only |

## 3. Where the terminal time goes today

### 3.1 Pipeline [R]

PTY -> orchestrator pump feeds `VtEngine` (vendored vt100; optional libghostty) ->
`activity::output()` wake -> UI loop reads `snap()` -> `render_html_trimmed` (`<pre class="vt">`,
one `<div>` per row, one `<span>` per style run) -> `gui/terminal.rs` splits into rows keyed by
content hash -> Blitz parses HTML per changed row -> stylo/taffy/parley -> blitz-paint ->
anyrender_vello_gpu (vendored, glyph atlas forced on) -> wgpu present.

Pacing: every feed wakes the loop; max 1 pass per 40 ms; only the focused pane is live [R].
S21 fix (4b7f4ab): renders/s ~1 -> ~10, UI thread 41 % -> 20 % on llvmpipe [R, commit message].

### 3.2 Spike breakdown, 235x49 coloured scroll, per frame [M]

| Stage | blitz-term (app path) |
|---|---:|
| vt feed | 0.09 ms |
| vt -> HTML | 0.35 ms |
| vdom diff + apply | 0.76 ms |
| stylo + taffy + parley | 0.96 ms |
| `paint_scene` (scene encode) | 6.3 ms |
| vello render, main-thread CPU excl. encode | 2.6 ms |
| **main-thread CPU total** | **9.6 ms** (runs 9.35-10.1) |
| render + raster + present wall (llvmpipe) | 20.9 ms |
| DOM nodes | 2,548 |

Reading: after keyed rows, DOM work is ~1.7 ms; ~9 of 9.6 ms is encode + vello CPU work. The
parser (0.09 ms) is not the bottleneck; repo bench: vt100 feed ~45 MB/s [R, `PERFORMANCE.md`].

### 3.3 S22 session input [S22]

- Release, Xvfb + llvmpipe, 1920x1080, colour ticker: 19-20 paints/s; PTY -> paint p50 135 ms, p95 160 ms.
- UI thread ~80 % idle, blocked in wgpu present; each full-window vello frame ~50 ms software-GPU time.
- Own CPU mostly vello encoding (clips/strips, glyph atlas) + parley glyph runs; DOM style/layout small.
- Blitz/vello repaints the whole window every frame (no damage regions). A native terminal repaints only dirty cells.

Repo docs agree: "repaints the whole window on every redraw (no paint damage tracking)"
(`PERFORMANCE.md`, `perf-2026-12.md`) [R]. Blitz plans "smarter paint invalidation" for 1.0 [W].
S22's ~50 ms vs the spike's ~21 ms render wall: different scope (full app at 1920x1080 vs
grid-only window at 2000x940). Not reconciled; both are llvmpipe.

### 3.4 Where ghostty-class terminals spend less [W][U]

PTY read thread -> parse -> retained cell grid -> render at most once per frame -> dirty rows to
GPU buffers -> glyph atlas -> instanced quads, 1-3 draw calls; no shaping per frame. Ghostty adds
SIMD parsing and a separate IO thread [W]; alacritty line-level damage [U]. Survey B splits
ghostty's lead 50-70 % render/coalescing, 20-30 % IO, 10-20 % SIMD [E]. Neil's parser is already
fast, so its gap is the renderer and frame pacing.

## 4. Candidates

Effort in person-weeks (pw) = survey B's estimate for one Rust+GPU developer [E]; survey A gave none.

### 4.1 Keep Blitz + custom-painted terminal (S22 direction)
- Perf model: terminal draws its own grid (own atlas) into a wgpu texture; Blitz composites it
  as an image [U]. Blitz still re-encodes and repaints the whole window each frame [R][S22].
  Damage: dirty rows inside the terminal only.
- Status: no custom-paint code exists in the repo; `origin/stage/term-paint` is an ancestor of
  HEAD with 0 commits ahead [R]. Hook name (`CustomPaintSource`, `wgpu_texture` example) [U].
- A11y/IME: existing AccessKit tree; terminal needs its own text mirror (~1 pw) [E]; IME is
  missing today and still missing after (Blitz roadmap "Composition / IME?") [W].
- Size: wgpu already linked; added code small, not measured. Effort 4-6 pw [E]. Risk low-medium.

### 4.2 Hand-rolled winit + wgpu, own widgets
- Perf model: best attainable. Spike wgpu-grid: 0.77 ms main-thread CPU/frame [M], with full
  cell-buffer upload each frame. Damage is up to us (dirty rows, scissor, redraw on PTY-dirty).
- Text: (a) vello + parley: measured 6.4 ms/frame in vello-rows [M], poor fit for a grid;
  (b) cosmic-text + glyphon 0.12 (atlas, plain raster, works on llvmpipe) [W];
  (c) swash/fontdue + own atlas (spike used fontdue, ASCII only) [M].
- Must build: widget tree, hit-test, focus, layout (taffy), scroll, virtual lists, text input,
  palette, forms, theming, clipboard, HiDPI, AccessKit tree per widget, IME, screenshot tests.
- Size: wgpu-grid spike 6.36 MB [M]; full app estimate 6-10 MB [U].
- Effort 20-32 pw whole app (terminal 3-5; a11y + IME 4-6) [E]. Risk: scope, a11y and IME correctness.

### 4.3 egui / eframe
- Perf model: immediate mode; layout + tessellation per repaint; reactive, idle ~0; no damage [W].
  Spike: 5.0 ms main-thread CPU (upper bound, includes llvmpipe GL setup); own `ui` 1.55 ms [M].
- Text: epaint atlas, galley cache. Backends wgpu or glow; no software renderer; `egui_kittest` snapshots [W].
- Maturity: pre-1.0, breaking release every ~2-3 months; 0.37 on docs.rs [W]; spike used eframe 0.38 [M].
- A11y: AccessKit [W]; painted grid needs own nodes. IME: improved in 0.35, weak on Linux before [W].
- `ScrollArea::show_rows` virtual list built in; egui_term is a toy [W].
- Size: spike 4.91 MB [M]. Risk: no retained tree, API churn, IME/a11y depth.

### 4.4 iced
- Perf model: Elm-style retained tree; 0.14 adds reactive rendering, primitive culling [W].
  Damage regions only in tiny-skia; wgpu redraws fully [W]. Text: cosmic-text; grid = custom widget [U].
- Maturity: 0.14.0 (Dec 2025), ~1 release/year, pre-1.0; COSMIC DE is the main user [W].
- A11y: **none upstream** (issue #552) [W]. IME: added in 0.14 [W]. No virtual list built in.
- Prior art: cosmic-term [U]. Size unverified. Not spiked. Risk: a11y gap blocks Neil.

### 4.5 gpui (Zed)
- Perf model: elements rebuilt per notify; batched GPU scene, instanced draws, glyph atlas;
  no damage (full scene, cheap) [U]. No software renderer; Xvfb tests risky [U].
- Maturity: crates.io 0.2.2 (Oct 2025); standalone repo announced 2026-11-23, release date open;
  in practice git pins or forks [W]. macOS primary; Linux, Windows less polished [U].
- A11y: forks only, upstream weak [W][U]. IME: present, uneven on Linux [U].
- Prior art: Zed terminal (merges same-style runs) [W]; gpui-component lists/dock/palette [W].
- Size 8-15 MB minimal [U]. Not spiked. Risk: versioning, a11y, compile times.

### 4.6 Slint
- Perf model: declarative retained, dirty-region partial rendering [U]; ListView virtualized.
  Renderers software, femtovg, skia, wgpu [W]; software suits Xvfb tests.
- Maturity: stable 1.x; 1.17 current; company-backed [W]. A11y: AccessKit [W]. IME via winit [U].
- Terminal: no low-level draw API on stable; CPU image per frame or wgpu underlay [W][U].
- Licence: GPL-3.0, royalty-free with visible attribution, or paid [W]: legal check needed.
- Size unverified. Not spiked. Risk: licence, DSL glue, awkward custom grid.

### 4.7 Xilem / Masonry (Linebender)
- Perf model: retained widget tree with passes; vello scene per frame [U]. Same parley + vello
  stack Neil uses, so its terminal cost is close to vello-rows (6.4 ms) unless a custom wgpu
  pass is possible (unverified) [M for vello-rows, U for the mapping].
- masonry 0.5.0 (2026-12-03), 0.x, breaks every release [W]. A11y: AccessKit first-class [W].
  IME: parley PlainEditor preedit [U]. Virtual list crate [W]; missing menus, palette, theming.
- Size 10-15 MB [U]. Effort 12-20 pw [E]. Risk medium-high (churn, small widget set).

### 4.8 Makepad
- All-shader (SDF) widgets, own GPU text, virtualized PortalList [U]; own platform layer, no
  wgpu/winit, so no shared device with Blitz [W]. No tagged releases [W]. A11y none, IME weak [U].
- Size 8-15 MB [U]. Effort 10-16 pw [E]. **Fails the a11y requirement.**

### 4.9 Floem (Lapce)
- Fine-grained signals, taffy layout, virtual list, wgpu/skia/tiny-skia renderers [W]. crates.io
  0.2.0 from 2024-11, git main far ahead [W][U]. A11y absent [W]; IME partial [U].
- Size 10-15 MB [U]. Effort 12-18 pw [E]. **Fails the a11y requirement.**

### 4.10 libghostty-vt + own renderer
- Terminal state only (C/Zig), not a UI stack. Rust libghostty-vt 0.2.0: render-state snapshot
  with dirty flags, key/mouse encoders; Zig needed in CI; API "still in flux"; !Send [W].
  Neil already has an optional `ghostty` engine feature [R].
- Parser is not Neil's bottleneck (0.09 ms/frame [M]): the gain is correctness and dirty
  tracking, not speed. Size +0.5-1.5 MB [U]; +1 pw glue [E]. Pairs with 4.1 or 4.2.

### 4.11 Comparison

| Option | Terminal main-thread CPU/frame | Damage | A11y | IME | Size | Maturity | Effort | Risk |
|---|---|---|---|---|---|---|---|---|
| Blitz as today | 9.6 ms [M] | none | AccessKit | none | 16.36 MB spike [M]; app 47.9 MB [R] | 0.3 beta, 0.8 alpha | 0 | perf gap stays |
| Blitz + custom-paint grid | grid ~0.77 ms [M] + Blitz window repaint (not measured) | terminal only | AccessKit + mirror | none | small add [U] | hook unverified | 4-6 pw [E] | low-med |
| Hand-rolled winit+wgpu | 0.77 ms [M] | ours | DIY AccessKit | DIY | 6.36 MB spike [M] | n/a | 20-32 pw [E] | high scope |
| egui | 5.0 ms upper bound [M] | no | AccessKit | improving | 4.91 MB spike [M] | 0.x, fast churn | not given | medium |
| iced | not measured | tiny-skia only | none | yes (0.14) | [U] | 0.14, yearly | not given | a11y blocker |
| gpui | not measured | no [U] | forks | uneven [U] | 8-15 MB [U] | git pins | not given | high |
| Slint | not measured | yes [U] | AccessKit | yes [U] | [U] | 1.x stable | not given | licence |
| Masonry | ~vello-rows 6.4 ms unless custom pass [M/U] | [U] | AccessKit | yes [U] | 10-15 MB [U] | 0.5, churn | 12-20 pw [E] | med-high |
| Makepad | not measured | [U] | none | weak | 8-15 MB [U] | unreleased | 10-16 pw [E] | reject (a11y) |
| Floem | not measured | [U] | none | partial | 10-15 MB [U] | 0.2.0 stale | 12-18 pw [E] | reject (a11y) |
| libghostty-vt | state only | dirty flags | n/a | n/a | +0.5-1.5 MB [U] | pre-1.0 | +1 pw [E] | Zig build |

## 5. Numbers from the spikes [M]

### 5.1 Method
- Workload `spikes/termgrid`: 235x49 grid on the app's own `neil-vt` + vendored vt100. Each frame
  feeds 1-3 new lines (scroll >= 1 line) with 16/256/truecolor fg+bg and bold, fixed seed.
  600 frames uncapped, window 2000x940, JetBrains Mono 14 px, row pitch 19 px, then 10 s idle.
- Per frame: wall, named stages, main-thread CPU (`/proc/thread-self/schedstat`), process CPU;
  plus peak RSS (VmHWM), first frame from exec, idle CPU. 3 runs each, one at a time.
- Binary: stripped release, root profile (opt-level "s", fat LTO, 1 CGU). Env: Xeon 2.30 GHz, 4 cores, **no GPU**; Xvfb; lavapipe/llvmpipe (Mesa 25.2.8, LLVM 20.1.2);
  rustc 1.97.0. Vulkan for blitz-term, vello-rows, wgpu-grid; OpenGL (glow) for egui-grid.
- Spikes: blitz-term = app path (DioxusDocument + blitz-paint + vendored vello renderer, own
  winit loop, no blitz-shell/a11y); vello-rows = parley row layouts cached by hash + same vello
  renderer, no DOM; egui-grid = eframe 0.38, one LayoutJob per row; wgpu-grid = one instanced
  16 B quad per cell, R8 atlas via fontdue, ASCII only, no shaping, whole buffer uploaded per frame.
- Code: `spikes/README.md`. wgpu-grid values = final rerun from the spike report; the raw
  `results-vk.txt` holds an earlier run (main-thread 0.69-0.76 ms, process CPU 50-58 ms/frame).

### 5.2 Results

| Metric | blitz-term | vello-rows | egui-grid | wgpu-grid | Transfers to real GPU? |
|---|---:|---:|---:|---:|---|
| **main-thread CPU / frame** | **9.6 ms** (9.35-10.1) | **6.4** (6.0-6.6) | **5.0*** (4.7-5.3) | **0.77** (0.75-0.78) | yes (CPU work; scale by CPU speed) |
| grid -> draw data | 0.35 + 0.76 | 0.58 | 0.40 | 0.25 | yes |
| style/layout/shaping | 0.96 | 0.45 | 1.1 | none | yes |
| scene encode | 6.3 | 4.1 | in frame | 0.19 p50 | yes |
| frame wall mean / p99 | 29.4 / 40 | 25.1 / 33 | 15.9 / 24 | 16.0 / 23 | **no** (llvmpipe raster) |
| render+raster+present wall | 20.9 | 19.8 | ~14 | 14.3 + 0.15 | **no** |
| process CPU / frame, all threads | 72 | 66 | 37 | 47 | **no** (includes software raster) |
| peak RSS | 262 MB | 253 MB | 138 MB | 153 MB | trend only |
| first frame | 318-368 ms | 281-308 ms | 83-164 ms | 93-111 ms | partly (includes lavapipe init) |
| idle CPU, 10 s | 0.0-0.1 % | 0.0 % | 0.0-0.2 % | 0.0 % | yes, but only "loop stops" |
| stripped binary | 16,358,720 B | 8,833,776 B | 4,907,360 B | 6,364,256 B | yes |

\* egui main-thread CPU includes llvmpipe GL vertex/setup on the calling thread: upper bound.
egui's own `ui` work is 1.55 ms. eframe `cpu_usage` agrees (4.9-5.5 ms).

### 5.3 llvmpipe limits

- Under llvmpipe the "GPU" is the CPU: 2000x940 raster on 4 cores. Wall frame time, fps and the
  render/present part are raster cost, not a GPU's. They do not transfer.
- blitz-term/vello-rows use the vendored renderer's fixed `AutoVsync` (some present wait cannot
  be excluded); wgpu-grid used Immediate. egui is GL, the rest Vulkan: raster is not like-for-like.
- RSS includes lavapipe. Repo data: container idle 214 MB vs ~116 MB on the owner's real
  hardware (`gui-memory.md`) [R]. Compare the order between spikes, not the absolute MB.
- Idle CPU = the loop stops redrawing. It says nothing about the app's timers.

### 5.4 How to read this on real hardware

- With a real GPU, each design's frame time is bounded below by its main-thread CPU column,
  scaled to your CPU. GPU raster time is not measured here.
- Blitz's terminal path costs ~9.6 ms CPU per frame on this 2.3 GHz Xeon before GPU work: over
  half of a 60 Hz budget (16.7 ms), and the rest of the window adds to it [R][S22].
- The cell grid costs ~0.77 ms CPU; the spike report estimates ~1 ms frame on a real GPU [E].
- The ratio (~12x) is the reliable result. Absolute ms will be lower on a fast desktop CPU.
- Latency (keypress -> paint) is not measured anywhere yet (`PERFORMANCE.md` "Not verified") [R].

## 6. Hybrid options

### 6.1 wgpu cell grid inside the Blitz window (unverified until spiked)
- Idea: share anyrender_vello_gpu's wgpu Device/Queue; render the wgpu-grid design into a
  texture; Blitz composites it in the terminal element via a custom paint source [U].
- **Unverified:** that blitz 0.3.0-beta.6 / anyrender 0.15 expose a custom paint source or
  texture registration usable from dioxus-native. Survey B recalls `CustomPaintSource` and a
  `wgpu_texture` example from the Blitz 0.1 era [U]. No such code is in the repo [R].
- Open cost: every terminal frame still makes Blitz re-encode and vello re-render the whole
  window [R][S22]. The grid itself drops to ~0.77 ms [M], but the window repaint does not go
  away. With panes, lists and strips on screen this may stay the dominant cost. Not measured.
- Mitigations to test: redraw the window only when the grid is dirty, at most once per frame;
  cache the rest of the scene (if vello/anyrender allows it [U]); vello_hybrid [U].
- Details: colour space, HiDPI, texture re-create on resize, a11y text mirror, preedit in texture [U].
- Variants: CPU raster of dirty rows into an image [U]; separate terminal window [U]; child
  windows / subsurfaces: fragile, not recommended [U].

### 6.2 Full stack change, and why partial redraw matters
- A switch gives control of damage: dirty-row upload, scissor, redraw only on PTY-dirty, no
  whole-window repaint for a terminal change. S22 asks to weigh this heavily.
- Cost: rewrite ~17-18k lines of gui/ + CSS [R], HTML/class adapters, a11y tree, IME, new
  screenshot baselines, new headless tests (roles_tests, node budgets).
- wgpu-grid already costs 0.77 ms CPU with full upload and full redraw [M]; dirty rows would cut
  more. Blitz has no damage tracking until 1.0 [W]: that, not the grid, is the limit of 6.1.

## 7. Provisional direction and open questions

Provisional (not a decision):
1. The terminal must stop going through DOM text + vello glyph paint; every option needs a cell grid.
2. First to test: Blitz UI + embedded wgpu cell grid (6.1). Lowest effort; keeps a11y, CSS, tests, size.
3. If the embedding is not possible, or the whole-window repaint keeps the frame far above
   the grid's own cost, the fallback is a full switch. Measured candidates: hand-rolled
   winit+wgpu (best numbers) or egui (smallest binary, AccessKit, fast to build). Masonry is
   the a11y-first alternative but shares the vello cost unless it allows a custom wgpu pass.
4. iced, Makepad, Floem: out for now (no a11y). gpui, Slint: not spiked; out unless round 2
   finds a reason (gpui versioning, Slint licence).

Open questions round 2 must settle:

| # | Question | How |
|---|---|---|
| Q1 | Does blitz 0.3.0-beta.6 / anyrender 0.15 / dioxus-native expose a custom paint source or texture hook? | read the pinned crate sources; build a minimal element with a wgpu texture |
| Q2 | Cost per terminal frame in the hybrid, with a realistic window (Line bar + 2-3 panes + lens) | same termgrid run inside the Blitz window; report grid ms and Blitz encode/render ms separately |
| Q3 | Can Blitz skip or cache the non-terminal scene on a terminal-only frame? | read blitz-paint/anyrender; test redraw gating |
| Q4 | Does a 2,000-session list scroll stay cheap in each top option? | new benchmark (below) |
| Q5 | What does dirty-row upload + scissor save in wgpu-grid? | add a damage mode to wgpu-grid |
| Q6 | A11y: terminal text mirror in AccessKit; can roles_tests stay? | prototype in the hybrid; list what a switch must rebuild |
| Q7 | IME: none today. What does each option give (winit Ime events, preedit draw)? | small preedit test under Xvfb with an input method, or mark as untestable here |
| Q8 | Screenshot tests: does `ui-shots.sh` still run, and what needs re-baselining? | run CHECK=1 on the hybrid build |
| Q9 | Binary size vs the 48,758,784 B gate (app at 47,922,568 B, 836,216 B headroom) | build the full app with the hybrid; hello-world size for any switch candidate |
| Q10 | Real-GPU numbers | one run of the spikes on real hardware (owner machine), if possible |
| Q11 | keypress -> paint and PTY -> paint latency | add an input injector + timestamp; S22 numbers are the baseline |

Spikes round 2 must run (top options: Blitz + embedded grid, hand-rolled winit+wgpu, egui):
- Same `termgrid` benchmark, same method and environment, plus a damage mode.
- 2,000-session list scroll (`NEIL_DEMO_FLEET=2000`-like data, sessions lens through all rows):
  main-thread CPU/frame, p99, RSS.
- Embedding feasibility (Q1-Q3); a11y/IME/screenshot checks (Q6-Q8); size against the gate (Q9).

## 8. Sources

Web (from the surveys; not all opened by this round):
- egui: https://dev.to/trystan_sarrade/how-i-took-my-rust-gui-from-135-mb-to-30-mb-by-ditching-the-gpu-2i7d , https://docs.rs/crate/egui/latest , https://docs.rs/crate/egui/0.37.0 , https://github.com/emilk/egui/discussions/4062 , https://newreleases.io/project/github/emilk/egui/release/0.35.0 , https://newreleases.io/project/github/emilk/egui/release/0.33.0 , https://newreleases.io/project/github/emilk/egui/release/0.33.3 , https://github.com/emilk/egui/issues/5889 , https://docs.rs/crate/egui_kittest/0.33.2/features , https://lib.rs/crates/egui_term
- iced: https://github.com/iced-rs/iced/releases/tag/0.14.0 , https://docs.rs/crate/iced_tiny_skia/0.14.0 , https://docs.rs/crate/oxiui-iced/0.2.1/source/README.md , https://www.mintlify.com/iced-rs/iced/advanced/performance , https://github.com/pop-os/cosmic-term
- gpui: https://zed.dev/blog/zed-decoded-linux-when , https://alphasignal.ai/news/zed-breaks-gpui-out-of-its-editor-monorepo-into-a-standalone-rust-package , https://baeseokjae.github.io/posts/native-app-for-coding-agents-rust-gpui/ , https://docs.rs/crate/rgpui/0.2.2/source/src/_accessibility.rs , https://docs.rs/crate/open-gpui/0.1.0/source/src/window/a11y.rs , https://vanuan.github.io/gpui-book/chapter_14.html , https://github.com/longbridge/gpui-component , https://docs.rs/crate/gpui-component/0.5.1/source/src/virtual_list.rs , https://git.secluded.site/zed/commit/925464cfc6cb26f2576816f8f02bbf7044e9f41b
- Slint: https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/ , https://slint.dev/blog/slint-1.15-released , https://raw.githubusercontent.com/slint-ui/slint/HEAD/LICENSE.md , https://docs.rs/crate/i-slint-backend-winit/1.9.2/source/accesskit.rs
- Blitz/Dioxus: https://github.com/DioxusLabs/blitz , https://github.com/DioxusLabs/blitz/issues/119 , https://github.com/DioxusLabs/dioxus/releases , https://github.com/DioxusLabs/anyrender
- Xilem/Masonry: https://docs.rs/crate/masonry/latest , https://github.com/linebender/xilem ; glyphon: https://docs.rs/crate/glyphon/latest
- Makepad: https://github.com/makepad/makepad ; Floem: https://github.com/lapce/floem , https://docs.rs/crate/floem/latest
- libghostty: https://github.com/ghostty-org/ghostty , https://docs.rs/crate/libghostty-vt/0.2.0/source/README.md , https://docs.rs/crate/libghostty-vt-sys/0.2.0/source/README.md
- Terminal perf: https://mitchellh.com/writing/ghostty-devlog-006 , https://mitchellh.com/writing/everyone-should-know-simd , https://ghostty.org/docs/install/release-notes/1-4-0 , https://sw.kovidgoyal.net/kitty/performance/ , https://github.com/jwilm/vtebench , https://danluu.com/term-latency/

Repo: `docs/PERFORMANCE.md`, `docs/BENCHMARKS.md`, `docs/design/{perf,size,size-breakdown}-2026-12.md`,
`docs/design/gui-memory.md`, `docs/design/cascivo-blitz-eval.md`, `vendor/*/PATCH.md`, `.github/workflows/perf.yml`, `spikes/README.md`.

### Not verified

- Blitz/anyrender custom paint source or wgpu-texture hook in the pinned versions (Q1).
- Cost of Blitz whole-window repaint with a texture-backed terminal (Q2, Q3).
- Any real-GPU frame time; the "~1 ms on a real GPU" figure for wgpu-grid is an estimate.
- Binary size and partial-redraw behaviour of iced, gpui, Slint, Masonry, Makepad, Floem; full hand-rolled app size.
- IME quality on any option, on any OS; Neil has no IME today.
- gpui standalone crates.io release status; iced/COSMIC AccessKit status.
- Ghostty/kitty/alacritty throughput and latency claims; survey B's split of ghostty's lead.
- S22 numbers (relayed, no committed code or doc; branch had 0 commits ahead).
- Keyed-rows crash at dioxus-vdom `mount.rs:683`: no trace in the repo.
- How many VM fields carry CSS class names (adapter cost on a switch).
- macOS and Windows behaviour of every option; all measurements are Linux/Xvfb.
