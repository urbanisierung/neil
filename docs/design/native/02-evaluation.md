> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# Native stack evaluation, round 2 of 3 (2026-12-10)

Question (unchanged): would a fully native Rust UI with no frontend library, or a much lighter
one, be much faster than dioxus-native/Blitz, above all for the embedded terminal? The user
compares Neil with ghostty and runs on real GPU hardware. Round 2 challenges round 1
(`01-study.md`), reports the decisive spikes, scores the options and ranks them. **Round 3 makes
the final recommendation and the plan.**

Origin tags as in round 1: **[M]** measured (`spikes/`, Xvfb + llvmpipe/lavapipe, 4-core Xeon
2.3 GHz, no GPU); **[S22]** relayed by the coordinator from the S22 session, not re-measured;
**[R]** repo code/docs; **[W]** web; **[U]** unverified claim; **[E]** estimate, not measured.

## 1. TL;DR

- The felt delay is most likely loop pacing, not per-frame CPU: 40 ms floor, 3-4 loop passes per output chunk, no DEC 2026 [R]; needs a trace.
- Blitz has a working custom-widget hook in the pinned crates; no Blitz patch needed [M][R].
- Terminal in a realistic window: DOM rows 11.5-12.2 ms, parley-run widget (S22 model) 12.1, wgpu-grid widget 3.8-4.1, + retained-frame patch 0.97-1.00 [M].
- The parley-run model saves nothing over DOM rows; the cost is vello glyph encode, not the DOM [M]. Must be re-run on S22's real widget.
- 2,000-row list: Blitz 6.34 ms, egui 2.70 (upper bound), hand-rolled 0.54 main-thread CPU/frame [M]; all acceptable.
- Full switch: egui 20-34 pw, hand-rolled 35-60 pw [E]. Gain over (C) on the terminal: ~0.2-0.3 ms/frame [M].
- Matrix (sec. 7): C 374, E 356, B 337, A 310, D 305, F 259 of 500. C over E is fragile (7 weight points flip it).
- Size: hybrid +58,560 B [M] does not fit the ~47 KB headroom the coordinator reports [S22] without first removing the HTML parser.
- Biggest missing datum: one run on the owner's real GPU. Second: a PTY->paint latency trace.

## 2. What round 1 got wrong or overstated

| # | Round 1 claim | Correction |
|---|---|---|
| 1 | "~12x" (9.6 vs 0.77 ms) is "the reliable result" | Main-thread CPU only. End to end in the same env: frame wall 29.4 vs 16.0 ms = 1.8x; process CPU 72 vs 47 ms/frame = 1.5x [M]. Present mode differs (AutoVsync vs Immediate), egui is GL: ratio noise ~±30 % [E]. |
| 2 | termgrid stands for the hot path | Worst case: uncapped scroll every frame, random 16/256/truecolor fg+bg + bold on every word, 2,548 DOM nodes [M]. Claude CLI output is a ~10 Hz spinner/status line plus streamed lines, mostly default colours [W]. Frames are rare and dirty areas small. Missing loads: keystroke echo, spinner tick, stream 1-3 lines per 30-50 ms, full-viewport redraw (`CLAUDE_CODE_NO_FLICKER=1`), flood. |
| 3 | wgpu-grid at 0.77 ms is attainable | Toy floor: no shaping, fallback, wide chars, emoji atlas, selection, cursor styles, underline variants, hyperlinks, scrollback view, search, HiDPI, resize re-atlas. Production grid ~0.5-1.5 ms at full change, <0.3 ms for 1 row; 3-6k LOC; 4-7 pw, not 3-5 [E]. |
| 4 | Custom paint hook "unverified" | It exists and works: `blitz_dom::Widget` + `object { data: CustomWidgetAttr }` [R][M] (sec. 3). |
| 5 | Hand-rolled switch 20-32 pw | 35-60 pw once a widget toolkit, a11y per widget, IME and 3-OS regression time are counted [E]. egui 20-34 pw [E]. |
| 6 | "Gap is renderer and frame pacing" | Pacing was named, then dropped from the plan. It is probably the larger share (below). |
| 7 | Synchronized output | Not mentioned. Neil reports DEC 2026 as unsupported [R]; ghostty supports it [W]. |

### 2.1 Pacing and DEC 2026, read from code (not traced)

- `crates/neil-ui/src/gui/app.rs:2574-2578`: hard 40 ms floor after every loop pass (25 passes/s) [R].
- `app.rs:2075-2116`: the terminal snapshot is a background job. Per pass, "run if asked" comes
  before "ask if due". One output chunk needs: pass 1 wake, pass 2 ask (then waits for another
  wake: more output, `OUT_HOLD` 250 ms at :535, or `LOOP_CAP` 1 s at :527), pass 3 spawn, pass 4
  apply. Then Dioxus re-render, blitz-shell redraw, FIFO present, blocking GPU wait [R, from the
  challenge, line numbers not re-checked].
- Renderer: `PresentMode::AutoVsync` (`vendor/anyrender_vello_gpu/src/wgpu/window_renderer.rs:302`)
  and `poll(wait_indefinitely)` after submit (`:488`) [R]. CPU and GPU do not overlap.
- `crates/neil-vt/src/queries.rs:401-403`: mode 2026 not implemented [R]. Claude's renderer then
  sends non-atomic redraws and Neil can paint torn intermediate states [W][U]. "Janky vs ghostty"
  may partly be this.
- Lower bound from the code path: ≥80-120 ms for an isolated echo; a lone chunk can wait up to
  250 ms [E]. This matches S22's p50 135 / p95 160 ms [S22] better than any per-frame CPU figure.
- S22 reports a fix for "a 40 ms UI-loop gap and a double repaint per output" via a blitz-shell
  poll patch [S22]. Not checked whether it is the same 40 ms floor or the 3-pass ordering. Round 3
  must read S22's diff before planning these fixes.

### 2.2 Why latency, not per-frame CPU, is what the user feels

- 135 ms PTY->paint [S22] is ~8 frames at 60 Hz. Ghostty-class: ~1 frame, 8-17 ms [U].
- On a desktop CPU, Blitz terminal CPU is ~4-7 ms/frame [E, sec. 5]. Removing all of it saves
  ≤7 ms of 135 ms. Per-frame CPU shows as flood throughput, fan and battery, not as echo delay.
- Exception: on software GL (VM, no GPU), whole-window raster (~50 ms/frame [S22]) adds directly
  to latency. The owner reports a real GPU, so this is the secondary case.

### 2.3 Fixes with no stack change [E: 1-2 pw total, from the challenge]

1. Remove the 40 ms floor for terminal-only passes, or drive it by a frame callback.
2. Ask and run the terminal job in the same pass, or snapshot synchronously (vt feed + HTML 0.44 ms [M]).
3. Coalesce to ≤1 redraw per vsync.
4. Renderer patch in the existing vendor fork: Mailbox/Immediate option; drop the blocking poll.
5. Implement DEC 2026 in neil-vt (hold paint while the mode is set; time-out as other terminals do [U]).
6. First: an input injector + timestamps for keypress->paint and PTY->paint (round 1 Q11).

## 3. Decisive spike 1: terminal inside a realistic window

Spike `spikes/hybrid-grid/`. Window 2720x1000: top bar (10 tabs), 40-row list, terminal box
2115x931, 30-line right pane. Chrome is static, so every frame is a terminal-only change. Same
235x49 flood, 600 frames uncapped; typing = 1 cell/frame (1.08 dirty rows/frame) [M]. Part times
by `CLOCK_THREAD_CPUTIME_ID`; renderer split via a timed copy of the vendored renderer [M].

**The "parley-run widget" is a model of S22's `gui/term_paint.rs`, written from vello-rows. It is
not S22's code.** S22's branch had not landed (`stage/term-paint` FETCH_HEAD = be79e59, no
`term_paint.rs`, at 17:0x) [R]. S22's blitz-shell poll patch is not modelled. **The comparison
must be re-run on the real widget when it lands.**

### 3.1 Main-thread CPU ms/frame, llvmpipe [M]

| Config | flood | typing | breakdown (flood) |
|---|---:|---:|---|
| DOM rows (app path, `blitz-term CHROME=1`) | 11.5, 12.2 | 11.05 | html+vdom 1.3; style/layout 1.0; encode 7.8-8.2; vello+present 2.9-3.1 |
| parley-run widget (S22 model) | 12.2, 12.1 | 12.11 (GATE+CACHE) | vt 0.10; shape 1.05; widget paint 0.89; encode 7.91; vello 1.58 |
| wgpu-grid widget, full window repaint | 4.07, 4.08, 3.83 | 4.14 | grid 0.56; style 0.13; encode (chrome) 2.10; vello 0.83; present 0.11; wait 0.18 |
| wgpu-grid widget + GATE (skip vdom on terminal frames) | 3.97 | | saves ~0.1 |
| wgpu-grid widget + GATE + CACHE (chrome Scene replay) | 4.68, 5.11 | 4.36 (+DAMAGE) | replay 2.7-2.9: slower than painting |
| **wgpu-grid widget + RETAINED** (renderer patch) | **0.97, 1.00** | **0.75, 0.88** (+DAMAGE) | build 0.22; upload/draw 0.16; blit+present 0.30; wait 0.10 |
| wgpu-grid standalone, full upload | 0.66 | 0.67 | |
| wgpu-grid standalone, DAMAGE | 0.83 | 0.61 | |
| round 1, no chrome: DOM rows / wgpu-grid | 9.6 / 0.77 | | |

Process CPU (mostly llvmpipe raster, does not transfer): DOM 103-108, grid 142-157, parley 127,
RETAINED 71 flood / 28-30 typing+damage ms/frame [M]. Load from a parallel spike: load average
0.9-2.4; repeats agree within ~0.6 ms [M].

### 3.2 Reading

- Grid widget vs parley model: 12.1 -> 4.0 ms (3x) with the window still repainted; 12.1 -> 1.0
  ms (12x) with RETAINED [M]. The grid itself is ~0.55 ms; the remaining ~3.3 ms is the static
  chrome re-encoded and re-rendered each frame [M].
- The parley model costs as much as DOM rows: vello encode of ~1,600 glyph runs + bg rects [M].
  If S22's real widget differs (fewer runs, glyph cache, damage), this result can change.
- Caching the chrome as an `anyrender::Scene` does not help: vello_gpu re-encodes on replay and
  resets its scene every frame [M][R]. Only a kept frame helps.
- Damage mode: dirty-row upload saves little CPU (184 KB full upload; instance build walks the
  grid anyway; +0.17 ms row compare on flood) [M]. The real saving is GPU raster where the target
  keeps content: llvmpipe process CPU 71 -> 28-30 ms/frame [M]. A swapchain image needs a full
  redraw, so damage only pays with RETAINED or a persistent grid texture.

### 3.3 What RETAINED is and what it costs to own

- Patch: the renderer draws into a persistent texture (`wgpu_context` `TextureConfiguration`
  already supports it), then blits to the swapchain. On a terminal-only frame the app skips
  Blitz paint and vello, draws dirty grid rows into the element rect, blits, presents. ~20 lines
  plus ~20 lines of timing marks in the spike copy [M].
- Lives in `vendor/anyrender_vello_gpu`, already a patched fork (glyph-atlas patch) [R]. Every
  anyrender/vello bump means a rebase [R].
- Spike quality: no resize, scale-factor or suspend handling; any DOM change, hover or animation
  needs a normal full frame (~4 ms here) [M]. Screenshot tests must cover the blit path.
- Hardening estimate: 1-3 pw plus rebase cost per upgrade [E]. Upstream has no paint-damage
  issue or PR; only a "smarter paint invalidation" line on the 1.0 roadmap [W].
- Real-app effect unknown: the Line bar, lens updates or a spinner elsewhere force full frames.
  The share of terminal-only frames in a real session is not measured.

### 3.4 Other effects (read from code, not built in the app)

- Focus/keys: keep a wrapper div with today's handlers; keys stay in the app path [R].
- Selection/copy: DOM text goes away; the grid needs its own selection (small) [E].
- A11y: `Widget` has no a11y hook (commented TODO) [R]. Needs a hidden DOM text mirror with
  `role=log`; per-change DOM cost not measured. **This applies to S22's widget too** [R].
- HiDPI/resize: atlas at `px*scale`, texture re-create and re-register; not tested (scale 1) [M].
- Screenshots: grid shows in `import -window root` captures [M]; every shot with a terminal
  needs a new baseline (fontdue glyphs differ from vello's) [M].
- Colour: texture `Rgba8Unorm`, premultiplied, matching vello's non-sRGB target [M][R].

### 3.5 Size [M]

| Build (stripped, root profile) | bytes | delta |
|---|---:|---:|
| blitz-term + chrome | 16,370,768 | |
| hybrid, no terminal renderer (`html`) | 16,462,672 | base |
| + wgpu grid (`html grid`) | 16,521,232 | **+58,560** |
| + parley-run widget (`html parley-widget`) | 16,548,784 | +86,112 |
| grid, no HTML parser (`grid`) | 15,669,072 | **-852,160** vs `html grid` |

- Gate 48,758,784 B (`.github/workflows/perf.yml:74-78`) [R].
- **Conflict:** round 1 used local app size 47,922,568 B = 836,216 B headroom [R, local build].
  The coordinator reports the PR head (1c548ff) ~47 KB under the gate [S22]. Not reconciled.
  Possible partial causes: growth since bf96293; CI build ~+74 KB over local
  (`docs/design/enterprise/round3.md:35`) [R].
- With ~47 KB headroom, +58,560 B does not fit. It fits only if the HTML parser removal (up to
  852,160 B in the spike; less in the app, where blitz-html is already opt-level "z" [R]) or
  another saving lands first. Replacing fontdue with skrifa/swash (already linked) shrinks the
  delta [E]. HTML removal requires that nothing else parses HTML (only `gui/terminal.rs` uses
  `dangerous_inner_html` [R]; other paths not checked).

## 4. Decisive spike 2: 2,000-session list scroll

Spike `spikes/listscroll/`. 2,000 rows shaped like `LensLine`, 1600x1000, 28 px rows; 500 frames
pixel scroll (~3.9 rows/frame) + 100 frames selection move [M]. Shared windowing function.

| Metric [M] | Blitz (app path) | egui 0.38 (glow) | hand-rolled wgpu |
|---|---:|---:|---:|
| main-thread CPU ms/frame mean (p99) | **6.34** (9.95) | **2.70** (4.65), upper bound | **0.54** (0.95) |
| breakdown | vdom 0.63; style/layout/shape 1.31; encode 3.59; vello 2.17 | `ui` 0.48; cpu_usage 2.86 | build 0.14; upload/submit 0.78; present 0.45 |
| frame ms mean / p99 (llvmpipe, no transfer) | 22.78 / 31.07 | 10.69 / 16.76 | 8.35 / 13.27 |
| peak RSS (with Mesa sw drivers) | 234 MiB | 118 MiB | 149 MiB |
| first frame | 320 ms | 69 ms | 129 ms |
| stripped binary | 16,328,592 B | 4,924,344 B | 6,326,176 B |
| spike LOC (main.rs) | 204 | 173 | 444 |

Reading:
- Same shape as the terminal: encode + vello CPU dominate Blitz; DOM diff is 0.63 ms [M].
- All three keep p99 frame <32 ms even on software raster [M]. The list is not the problem.
- Unfair to Blitz in one way, kind in another: egui/wgpu hard-code the lens widths (no layout
  engine); the spike has no blitz-shell, AccessKit or listeners; the app pages instead of pixel
  scrolling, so real scroll frames are rarer [M][R].
- hand-rolled has no shaping, fallback or bidi; a product build needs parley or cosmic-text per
  row, not measured [M].
- Real app with `NEIL_DEMO_FLEET=2000` not driven: no built binary, full build over budget [M].

## 5. Real-GPU reading

What transfers from llvmpipe [M][R]:
- Main-thread CPU (DOM, style, encode, vello CPU strip prep, grid build): yes, scaled to CPU speed.
- Frame wall, fps, process CPU, render/present, RSS absolute: no (software raster, Mesa loaded).
- Ratios between options on main-thread CPU: yes, with ~±30 % present/driver noise [E].

Estimate for a current desktop CPU, assumed 2-2.5x the Xeon's single-thread speed [E]. GPU
raster time is not measured anywhere; the GPU column is a guess for a discrete/modern iGPU [E].

| Option | main-thread CPU, Xeon [M] | desktop CPU [E] | GPU raster [E] | 60 Hz (16.7 ms) | 120 Hz (8.3 ms) |
|---|---:|---:|---:|---|---|
| A: parley-run widget (model) + chrome | 12.1 | 4.8-6.1 | 1-2 | fits | tight on flood |
| B: wgpu-grid widget + chrome | 4.0 | 1.6-2.0 | 1-2 | fits | fits |
| C: B + RETAINED, terminal-only frame | 1.0 | 0.4-0.5 | <0.5 | fits | fits |
| D: egui (grid, no chrome) | 5.0 upper / 1.55 own | 0.6-2.5 | <1 | fits | fits |
| E: hand-rolled grid (toy) | 0.77 | 0.3-0.4 | <0.5 | fits | fits |
| F: Masonry (vello-rows, no chrome) | 6.4 + chrome | 2.6-3.2 + chrome | 1-2 | fits | likely fits |

- On a real GPU every option fits 60 Hz for the terminal. The differences are battery/CPU% and
  120 Hz headroom, not latency (sec. 2.2) [E].
- S22's ~50 ms full-window frame is software-GPU time [S22]; on real hardware vello_gpu raster is
  expected at ~1-2 ms [E]. Whole-window repaint matters mostly on software GL.
- **No real-GPU run exists.** One run of `spikes/run.sh` (blitz-term CHROME=1, hybrid-grid
  grid/parley/RETAINED, wgpu-grid, egui-grid) on the owner's machine, with GPU model, refresh
  rate and compositor noted, is the biggest missing datum.

## 6. Cost of a full switch, honestly

What must be rebuilt (egui or hand-rolled) [R]:
- `gui/` 16,160 LOC (wc; round 1 said 16,924 incl. other counting), 202 `rsx!`, 76 components.
- Layout of ~40 views now in flex/grid CSS; 145 overflow scroll sites.
- Theming from 1,136 CSS lines (`--cv-*` vars, dark/light).
- Text wrapping, ellipsis, selection, hover/focus states; inline SVG charts (`gui/chart.rs`).
- A11y roles per element; `gui/roles_tests.rs` (404 LOC) and 46 tests in gui/.
- 168 screenshot baselines (`scripts/ui-shots.sh`).
- HTML/class adapters in neutral code: few (`stage/other_pane.rs:125`, `render.rs`, neil-vt `html.rs`).
- Terminal grid production features (shaping, fallback, wide/emoji, selection, cursor styles,
  hyperlinks, HiDPI): needed in B/C too, so not a switch-only cost.

| | egui | hand-rolled winit+wgpu |
|---|---|---|
| Effort [E] | 20-34 pw (views 18-30, shots 1-2, a11y tests 1-2) | 35-60 pw (above + layout via taffy, scroll, focus, text input render, clipboard, menus, AccessKit per widget, IME) |
| Missing for free | retained tree, CSS layout; IME better since 0.35 [W] | everything |
| Churn | breaking release every ~2-3 months [W] | own code; winit/wgpu bumps |

What is gained [M unless noted]:
- Terminal CPU/frame vs C: 0.77 (E toy) vs 0.97-1.00 (C) flood; 0.61-0.67 vs 0.75-0.88 typing.
  Gain ~0.2-0.3 ms. Vs B: ~3 ms. Vs A (model): ~11 ms.
- Full damage control, including non-terminal views (E only).
- List frame: 0.54 (E) / 2.70 (D) vs 6.34 ms (Blitz).
- Binary: renderer group 7.42 MB of 29.4 MB named symbols [R, `size-breakdown-2026-12.md:57`];
  a switch frees ~8-10 MB [E]. Hello-world: egui 4.9 MB, wgpu 6.4 MB vs Blitz 16.4 MB.
- RSS (llvmpipe-inflated): 118-153 vs 234-262 MiB. First frame: 69-164 vs 318-368 ms.

Cost of staying [R]: dioxus 0.8.0-alpha.4, blitz 0.3.0-beta.6 pre-release pins; 4 vendored
crates (`anyrender_vello_gpu`, `blitz-net`, `blitz-shell`, `vt100`); plus S22's blitz-shell poll
patch [S22] and, for C, the RETAINED patch. Each pin bump means rebasing these. Not priced in
round 1; estimate ~0.5-1 pw per upstream bump [E].

## 7. Weighted decision matrix

Weights start from the challenger's proposal. Changes: "partial redraw" split out as its own
criterion at 15, per the coordinator; funded by throughput -7, migration -2, maintenance -2,
correctness -2, whole-UI perf -2. Size stays at 5 because headroom may be only ~47 KB.

| Criterion | W | Measured by |
|---|---:|---|
| Perceived terminal latency (keypress/PTY->paint, end state) | 25 | sec. 2.1-2.2, 5 |
| Partial redraw (terminal-only frame skips the rest; damage) | 15 | sec. 3 |
| Terminal throughput/CPU under flood | 8 | sec. 3.1 |
| Migration cost and risk | 18 | sec. 6 |
| A11y parity | 12 | sec. 3.4, 6 |
| Long-term maintenance | 8 | sec. 6 |
| Terminal correctness (wide/emoji, fallback, selection, DEC 2026) | 6 | sec. 2 |
| Binary size vs gate | 5 | sec. 3.5, 6 |
| Whole-UI perf (list scroll, first frame) | 3 | sec. 4 |
| **Sum** | **100** | |

Options: (A) Blitz + S22 parley widget + pacing/DEC 2026 fixes; (B) A + wgpu cell-grid widget;
(C) B + RETAINED renderer patch; (D) egui full switch; (E) hand-rolled winit+wgpu; (F) xilem/masonry.
D, E, F are assumed to get the pacing and DEC 2026 fixes as part of the rewrite. Scores 1-5.

| Criterion (W) | A | B | C | D | E | F |
|---|---|---|---|---|---|---|
| Latency (25) | 3: pacing fixed; 12 ms model frame tight at 120 Hz | 4: 4 ms frame | 5: 1 ms terminal frame | 4: cheap, full repaint | 5: best floor | 3: vello glyph cost like A |
| Partial redraw (15) | 1: whole window re-encoded | 2: grid cheap, chrome 3.3 ms/frame | 4: terminal frames skip vello; DOM change = full frame | 2: no damage | 5: full control | 2: full vello scene [U] |
| Throughput (8) | 1: 12.1 ms | 3: 4.0 ms | 4: 1.0 ms | 3: ≤5.0 ms | 5: 0.77 ms (toy) | 2: ~6.4 ms + chrome |
| Migration (18) | 5: S22 code + 1-2 pw | 4: + 4-7 pw grid | 3: + 1-3 pw fork patch | 2: 20-34 pw | 1: 35-60 pw | 2: 12-20 pw [E], widget gaps |
| A11y (12) | 4: AccessKit kept; terminal mirror needed | 4: same | 4: same | 3: AccessKit, rebuild all roles | 2: DIY tree | 3: AccessKit, rebuild |
| Maintenance (8) | 3: pre-release pins + 5 patches | 3: same + own grid | 2: + renderer fork patch | 3: egui churn, no vendored patches | 2: own toolkit | 2: 0.x, breaks each release |
| Correctness (6) | 4: parley shaping/fallback free | 3: grid must build them | 3: same | 3: same | 3: same | 4: parley |
| Size (5) | 4: no new add beyond S22 | 3: fits only after HTML removal | 3: same | 5: ~-10 MB | 5: ~-10 MB | 4: 10-15 MB [U] |
| Whole-UI (3) | 2: list 6.34 ms | 2 | 2 | 4: 2.70 ms | 5: 0.54 ms | 2: vello [U] |
| **Total (of 500)** | **310** | **337** | **374** | **305** | **356** | **259** |

Sensitivity:
- C vs E (lead 18): carried by migration (+36 for C) and a11y (+24). Moving 6 points from
  migration to partial redraw ties them; 7 points puts E first. E's perf scores assume a toy grid
  reaches production at similar cost; migration risk is time-to-value (weeks vs a year).
- B vs C (37): rests on RETAINED working in the real app. If most frames are full frames
  (spinner, lens updates), C's partial-redraw score drops to 2: C = 344, behind E (356), ahead of B.
- A vs B (27): rests on the parley model. If S22's real widget measures ≤5 ms in the same
  harness, A's latency/throughput rise to 4/3: A = 351, ahead of B and close to C.
- D vs A (5): near tie. Lowering migration weight by 3 puts D ahead of A, never ahead of C.
- Raising latency weight does not change the order between C and E (both 5).
- F is last under every tested shift: it keeps the vello glyph cost and adds a rewrite.

## 8. Result

Ranking: **1. C** (Blitz + grid widget + retained frame), **2. E** (hand-rolled), **3. B**,
**4. A**, **5. D** (egui), **6. F** (Masonry).

Decided by round 2:
- A full switch is not justified by the terminal numbers: inside Blitz, C reaches 0.97-1.00 ms
  vs E's toy 0.77 ms [M]; the remaining gap is ~0.2-0.3 ms for 35-60 pw [E].
- The terminal must leave vello glyph encode: DOM rows and the parley-run model both cost ~12 ms [M].
- The Blitz custom-widget hook works without a Blitz patch [M].
- The list does not force a switch: Blitz's 6.34 ms is acceptable on a real GPU [M][E].
- Masonry is out. iced, Makepad, Floem stay out (a11y) [W].

Still open:
- Is pacing the dominant latency? (needs a trace)
- Does S22's real widget behave like the parley model?
- Share of terminal-only frames in a real session (decides C over B).
- Real-GPU frame times; size headroom (47 KB vs 836 KB); a11y mirror cost.

Kill criteria that reopen a full switch (thresholds proposed here, [E]):
1. After pacing + DEC 2026 + B or C, PTY->paint p50 on the owner's machine > 33 ms (2 frames at
   60 Hz) or keypress->paint p95 > 50 ms, with the trace showing Blitz paint as the cause.
2. RETAINED cannot handle resize/scale/suspend robustly, or breaks on two consecutive anyrender bumps.
3. A Blitz/dioxus pin bump costs > 2 pw, or upstream has no release for 6 months.
4. The a11y text mirror cannot keep `roles_tests` green or costs > 1 ms per terminal update.
5. Size: the hybrid cannot fit the gate even after HTML parser removal.
6. The owner runs software GL and C still leaves whole-window frames > 30 ms on common paths.

Inputs round 3 needs:
1. **S22 real widget numbers**: run `term_paint.rs` in the `hybrid-grid` harness (same chrome,
   flood + typing) and with S22's blitz-shell poll patch; replaces the parley model.
2. **Real-GPU run** on the owner's machine (spike set in sec. 5).
3. **Latency trace**: injector + timestamps, keypress->paint and PTY->paint, before and after
   the sec. 2.3 fixes; separate pacing from paint.
4. **Size relief**: reconcile 47 KB vs 836 KB headroom on PR head; measure HTML parser removal
   in the real app; fontdue -> skrifa/swash.

What round 3 must plan (not done here): order of latency instrumentation, pacing and DEC 2026
fixes; the gate between S22's widget and the grid widget; whether RETAINED goes into the vendor
fork and how it is tested (resize, scale, suspend, screenshots); the a11y mirror; production
grid features; CI pinned to ubuntu-24.04 for any new workflow [S22]; and the kill-criteria checks.
