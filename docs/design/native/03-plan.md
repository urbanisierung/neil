> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# Native stack, round 3 of 3: analysis and plan (2026-12-10)

Question: would a fully native Rust UI with no frontend library, or a much lighter one, give a
big performance gain over dioxus-native/Blitz, above all for the embedded terminal? The user
compares Neil with ghostty on real GPU hardware and finds Neil far slower.
Base: [`01-study.md`](01-study.md) (round 1) and [`02-evaluation.md`](02-evaluation.md)
(round 2). Their tables are not repeated here; links go to their sections.

Origin tags as before: **[M]** measured (`spikes/`, Xvfb + llvmpipe/lavapipe, 4-core Xeon
2.3 GHz, no GPU); **[S22]** relayed from the S22 session, not re-measured; **[R]** repo code or
docs (read this round unless noted); **[W]** web; **[U]** unverified claim; **[E]** estimate.

State of S22 at writing (17:44Z): `git fetch origin stage/term-paint` gives FETCH_HEAD
`be79e59`, an ancestor of HEAD. `git log HEAD..FETCH_HEAD` is empty and
`crates/neil-ui/src/gui/term_paint.rs` does not exist there [R]. **S22's widget has not landed;
nothing of it is folded in.** The PR head (`1c548ff`, PR 5) also has no `term_paint.rs`, and
`vendor/blitz-shell/PATCH.md` there still lists only the key-handling change, so S22's
blitz-shell poll patch is not on any pushed branch either [R].

## 1. Recommendation

1. No full stack switch. A native UI would not close the ghostty gap faster or cheaper.
2. Most of the felt delay is Neil's own loop pacing, not Blitz. Fix it first, inside Blitz (P1).
3. The big render gain is specific to the terminal: a wgpu cell grid as a Blitz widget (P2),
   then a retained frame for terminal-only frames (P3). Both run inside the current Blitz window.
4. P2 replaces S22's widget only if it beats the real widget by >= 2x and >= 3 ms per frame
   in the same harness (sec. 4, P0.3).
5. Measure first (P0): no latency probe exists and no real-GPU number exists.
6. A full switch stays a documented option. P5 reopens it if a kill criterion fires (sec. 3).
7. Expected end state: PTY->paint p50 <= 33 ms on the owner's GPU (from ~135 ms) [E].
8. Expected remaining gap to a ghostty-class ~1 frame [U]: flood throughput (parser
   45 MB/s [R]) and IME. A UI switch does not fix either one.

## 2. Reasoning

### 2.1 Facts that decide it

| # | Fact | Numbers | Tag |
|---|---|---|---|
| F1 | The loop needs several passes per output chunk, and each pass waits >= 40 ms | `gui/app.rs:2576-2578` floor; run (`:2075`) is checked before ask (`:2115`), so a lone chunk waits for the next wake: more output, `OUT_HOLD` 250 ms (`:535`) or `LOOP_CAP` 1 s (`:527`); `Bg::poll_done` stays pending when no job runs (`:461`). Re-checked this round. | [R] |
| F2 | The measured latency matches the pacing, not the per-frame CPU | PTY->paint p50 135 / p95 160 ms | [S22] |
| F3 | Per-frame paint CPU is small next to F2 on a real GPU | S22 model 12.1 ms on the Xeon -> 4.8-6.1 ms on a desktop CPU; grid 1.6-2.0; retained 0.4-0.5 ([02 sec. 5](02-evaluation.md#5-real-gpu-reading)) | [M]+[E] |
| F4 | Inside Blitz, the terminal reaches near the native floor | grid widget + retained 0.97-1.00 ms flood vs hand-rolled toy 0.77 ms ([02 sec. 3.1](02-evaluation.md#31-main-thread-cpu-msframe-llvmpipe-m)) | [M] |
| F5 | A switch buys ~0.2-0.3 ms/frame on the terminal for 20-60 pw | [02 sec. 6](02-evaluation.md#6-cost-of-a-full-switch-honestly) | [M]+[E] |
| F6 | The glyph cost is vello encode, not the DOM: a parley-run widget does not help | DOM rows 11.5-12.2 ms vs parley-run model 12.1 ms | [M] (model, not S22 code) |
| F7 | Size headroom is too small for any new renderer until the HTML parser goes | gate 48,758,784 B (`perf.yml`, step "Binary size (budget 46.5 MiB)"); PR head ~47 KB under [S22]; grid +58,560 B, parley model +86,112 B, no parser -852,160 B in the spike [M] | [R][S22][M] |
| F8 | CI cannot see paint today | stage-probe's "frame" is the Dioxus `App` body only (`perf::frame_start` at `app.rs:1007`, `frame_end` at `:4265`); budget 2,000 us p95 | [R] |

### 2.2 Expected share of the ghostty gap per step

The gap is taken as PTY->paint p50 ~135 ms [S22] minus ~8-17 ms for ghostty [U], so about
120 ms. That figure is from llvmpipe. No real-GPU baseline exists; P0 measures one. Shares are
for the owner's real GPU, from reading the code. All of them are [E].

| Step | Mechanism | Share of the ~120 ms | Confidence |
|---|---|---:|---|
| P1 loop pacing (job order, 40 ms floor, wake) | removes 2-3 waits of >= 40 ms each | 65-85 % | medium: code read twice, no trace; overlap with S22's unseen fix unknown |
| P1 present mode / blocking poll | up to 1 vsync interval (16.7 ms at 60 Hz) | 5-12 % | medium-low: depends on driver and compositor |
| P1 DEC 2026 | no torn frames; fewer useless paints | ~0 % latency; removes visible jank | high that it is needed; effect not measurable as ms |
| P2 grid widget vs S22 widget | 4.8-6.1 -> 1.6-2.0 ms per frame | 2-4 % | medium; depends on S22's real numbers |
| P3 retained frame | 1.6-2.0 -> 0.4-0.5 ms per terminal-only frame | ~1 % (real GPU); large on software GL | medium-low: share of terminal-only frames unknown |
| Full switch beyond P3 | 0.2-0.3 ms per frame | < 0.5 % | medium |

On software GL the order changes. There, whole-window raster (~50 ms per frame [S22]) adds
directly to latency, and only P3 removes it. Process CPU per frame under llvmpipe: grid widget
142-157 ms, parley model 127, DOM 103-108, retained 71 flood and 28-30 typing [M]. **P2 without
P3 makes software raster worse** (sec. 7).

The rest of the gap after P3: flood throughput (vt100 feed ~45 MB/s [R, `PERFORMANCE.md`],
ghostty uses SIMD parsing [W]); no IME; ghostty's separate IO thread [W]. libghostty-vt
(sec. 3) addresses the first one. A UI toolkit change addresses none of them.

### 2.3 Not measured

- Any latency, in any build: keypress->paint and PTY->paint. The S22 figures are relayed.
- Any real-GPU frame time. Any macOS or Windows number.
- S22's real widget, and S22's blitz-shell poll patch (neither one is pushed).
- The current DOM path at the PR head. Commit `a83b0ed` went back to **one** inner HTML
  for the whole grid, because keyed rows crashed (dioxus-vdom `mount`). Every update now
  re-parses the full grid. Round 2's DOM baseline used keyed rows, so it is optimistic for the
  PR head [R].
- The share of terminal-only frames in a real claude session (this decides P3).
- The cost of an a11y text mirror per update. The real size of the HTML-parser removal in the app.

Confidence in "no switch": high. The decision depends on F1-F5. A switch can only beat
inside-Blitz by the F5 margin, and the latency gap is from pacing. Confidence in the exact
shares in 2.2: low to medium, until P0.1 gives a trace.

## 3. Options rejected, and what reopens them

Every check runs at P5, or earlier when its own measurement gives a result. "Owner GPU" means
`scripts/latency-probe.sh` (P0.1) on the owner's machine.

| Option | Why rejected now | Kill criterion that reopens it (measurable) |
|---|---|---|
| E: hand-rolled winit+wgpu UI | 35-60 pw [E] for ~0.2-0.3 ms/frame [M] | after P1+P2(+P3): owner-GPU PTY->paint p50 > 33 ms or key->paint p95 > 50 ms, **and** the probe split shows Blitz paint+present > 50 % of it |
| D: egui full switch | 20-34 pw [E]; no retained tree; breaking release every 2-3 months [W] | as E; or the sessions lens scroll p95 > 16.7 ms on the owner GPU with 2,000 sessions; then first an egui slice spike (one view), not a switch |
| F: Masonry/Xilem | keeps the vello glyph cost (vello-rows 6.4 ms [M]) and adds a rewrite | a Masonry release with a custom wgpu paint hook **and** E/D reopened |
| iced, Makepad, Floem | no upstream a11y [W] | upstream AccessKit support released, **and** E/D reopened |
| gpui, Slint | git pins / licence [W]; not spiked | gpui on crates.io with an a11y tree, or Slint licence cleared, **and** E/D reopened |
| Stay on S22 widget only (no P2) | model says 12.1 vs 4.0 ms [M] | P0.3: real S22 widget within 1.3x or 1.5 ms of the grid in the harness |
| Separate terminal window / child surface | no cross-platform child-surface API in winit [U] | never planned; reopen only if the Blitz widget hook is removed upstream |
| CPU raster of dirty rows (`anyrender_vello_cpu`, in Cargo.lock) | helps only software GL, and only with damage [R] | owner runs software GL **and** P3 fails its gate |
| libghostty-vt engine | parser is 0.09-0.12 ms/frame [M]; needs Zig in CI [W] | after P1-P3, flood (`cat` of 100 MB) wall time > 3x ghostty's on the owner's machine, with vt feed > 30 % of UI-side CPU |

Blitz-side kill criteria (from [02 sec. 8](02-evaluation.md#8-result), with numbers set here):
- **K-pin:** a dioxus/blitz pin bump costs > 2 pw, or there is no upstream release for 6 months.
- **K-retained:** P3 fails the resize/scale/suspend tests after 2 pw of hardening, or its
  rebase takes > 3 days on two upstream bumps in a row.
- **K-a11y:** the terminal mirror costs > 1 ms main-thread CPU per update, or
  `gui/roles_tests.rs` cannot stay green.
- **K-size:** the app with P2 cannot fit 48,758,784 B (CI figure) after the parser is removed.
- **K-swgl:** the owner uses software GL and, after P3, common frames still take > 30 ms.

## 4. Phased plan

Rules for all phases:
- Each task has a test or a measurement first, then the change, then a commit. Keep commits
  small; each commit must leave the app shippable.
- A new renderer path is behind cargo feature `term-grid` (neil-ui) and runtime
  `NEIL_TERM=grid|paint`. `paint` is S22's widget. The old path stays the fallback until the
  exit gates pass. Rollback = flip the default, then revert the phase's commits.
- The UI thread never blocks. Probe stamps go into atomics; the `neil-probe` thread prints them
  (`perf.rs::start_probe`).
- Exit gates in every phase: `cargo fmt --check`; `cargo clippy --all-targets --features gui
  -- -D warnings`; `cargo test -p neil-ui --features gui` and `-p neil-vt`; CI `perf` job
  "desktop probe" green (size, start, idle, demo 2000, stage probe); `CHECK=1
  scripts/ui-shots.sh` green (9,000 px budget, 168 shots); release-build matrix builds on
  Linux, macOS and Windows.
- Any new CI job or workflow pins `runs-on: ubuntu-24.04`.
- Measure in two places. CI-safe proxy: llvmpipe main-thread CPU ms per frame. Truth: the
  owner's real GPU, plus the latency probe.
- Size numbers are CI bytes. CI builds about 74 KB larger than a local build (`perf.yml`
  comment) [R]. Each phase has a budget. The running total must stay <= 48,758,784 B.
- Each phase ends with a fresh review session (opus-class, `/code-review high`) before merge.

### P0: measure and unblock

Goal: replace estimates with a trace, a real-GPU run, the real S22 widget numbers, and headroom.
Owner: opus-class session for P0.1-P0.3 (timing, vendored shell, harness); sonnet-class for
P0.4 scripts and P0.6 workloads. Effort 2-3 pw [E].
Entry: none. It can start now, in parallel with S22.

| # | Task | Files | Test / measurement first | Expected | Commit |
|---|---|---|---|---|---|
| P0.1a | Latency stamps: key in window hook, PTY write, PTY read wake, snapshot done, signal write, `App` render, present returned. Matched by `VtEngine::generation()` | `crates/neil-ui/src/perf.rs` (new ring `lat`), `crates/neil-core/src/activity.rs` (`output()` stamp), `gui/app.rs` (`:3517` hook, `:2079` job, `:2095` write), `gui/terminal.rs` (`:206`, `:401`), `vendor/blitz-shell/src/window.rs` redraw (post-render callback) + `PATCH.md` | unit tests in `perf.rs`: stamp matching, percentiles, disarmed = 1 atomic load | probe prints `lat key_paint p50/p95, pty_paint p50/p95, split ...` once a second | 1 |
| P0.1b | Injectors: xdotool on X11; in-app injector `NEIL_LAT_INJECT=N` (synthetic chord through the same keymap path) for Wayland, macOS, Windows | `perf.rs`, `gui/app.rs` | test: the injector is off unless the env is set | works headless and on the owner's desktop | 2 |
| P0.1c | `scripts/latency-probe.sh BIN` (Xvfb by default, `NO_XVFB=1` for a real display): echo via `cat` shell, 200 keys at 50-150 ms; PTY->paint on the demo ticker (`NEIL_DEMO_TICKER=1`, `apps/neil-desktop/src/demo.rs`); budgets `BUDGET_KEY_P95_MS`, `BUDGET_PTY_P50_MS` | new script | dry run on HEAD; record baseline | first latency numbers in the repo | 3 |
| P0.2 | Paint time in the stage probe: shell redraw start -> present returned, `paint_us` p50/p95 per pane count; printed, not gated yet | `perf.rs`, `scripts/stage-probe.sh` | baseline at 1/2/3 panes | CI sees paint for the first time (F8) | 4 |
| P0.3 | S22 real widget in the harness: copy `term_paint.rs` to `spikes/hybrid-grid/src/s22.rs`, `HYBRID=s22`; run flood + typing, `CHROME=1`, `SCREEN=2800x1100x24 RUNS=3` | `spikes/hybrid-grid/src/{main,s22}.rs`, `spikes/README.md` | runs as soon as S22 lands; blocked until then | numbers for the threshold below | 5 |
| P0.4 | Real-GPU run on the owner's machine: `spikes/run.sh` set from [02 sec. 5](02-evaluation.md#5-real-gpu-reading) + `latency-probe.sh NO_XVFB=1` + stage-probe paint; record GPU, driver, OS, refresh rate, compositor | results in `docs/design/native/04-results.md` | n/a | first real-GPU numbers | 6 |
| P0.5 | Size: reconcile 47 KB vs 836,216 B headroom (local build of `1c548ff` vs CI log); build without dioxus-native `html` once the terminal has no `dangerous_inner_html` (S22 widget path; only `gui/terminal.rs` uses it [R]); then drop `"html"` from `crates/neil-ui/Cargo.toml:25` and blitz-html's profile entry (`Cargo.toml:160`) | `crates/neil-ui/Cargo.toml`, `Cargo.toml` | measure `stat -c %s target/release/neil` before and after; `cargo tree -i blitz-html` empty | headroom >= 350,000 B (CI) [E target]; spike said up to -852,160 B | 7 |
| P0.6 | Realistic workloads in termgrid: `WORKLOAD=spinner` (10 Hz status line), `stream` (1-3 lines / 40 ms), `redraw` (full viewport, as `CLAUDE_CODE_NO_FLICKER=1`), `echo` | `spikes/termgrid/src/lib.rs` (`step_env`) | each workload's byte stream is fixed by seed | used by P0.3, P2, P3 | 8 |

**P0.3 threshold (the gate between S22's widget and the grid).** Compare S22 = `HYBRID=s22`
and G = `HYBRID=grid` in the same harness: main-thread CPU ms/frame, mean of 3 runs, flood,
llvmpipe.
- **Go to P2** if S22 >= 2.0 x G **and** S22 - G >= 3.0 ms. Model prediction: 12.1 vs 4.0
  (3.0x, 8.1 ms) [M].
- **Stop P2** if S22 < 1.3 x G **or** S22 - G < 1.5 ms. S22 stays. P3 is dropped (the retained
  frame needs a non-vello terminal), and P5 runs next.
- **Grey zone** (between the two): use P0.4. Go if S22's paint p95 on the owner GPU is > 4 ms
  per terminal frame (half of a 120 Hz frame), or flood paints/s < refresh rate. Otherwise stop.
- The typing workload must point the same way. If flood and typing disagree, typing decides
  (it is closer to the felt case).

Exit gates: common gates; latency and paint probes print on HEAD; P0.3 verdict written down;
size headroom >= 350,000 B or open question Q2 answered.
Perf target: none (baseline phase). Size budget: net <= -350,000 B [E] (from the parser removal).
Probe code <= +8,192 B.
Risks: S22 lands late, so P0.3 waits (P1 does not depend on it). The parser removal can
save much less than 852 KB, because blitz-html is already opt-level "z" [R]. A Wayland
owner cannot use xdotool (P0.1b covers this).
Rollback: the probe is inert without `NEIL_PERF`. For the parser removal, re-add the feature.

### P1: latency fixes inside Blitz

Goal: remove the pacing waits (F1) and the present stall. Implement DEC 2026.
Owner: opus-class for P1.1-P1.4 (loop semantics, vendored renderer). Sonnet-class for P1.5
(neil-vt, test-driven). Effort 1-2 pw [E].
Entry: P0.1 and P0.2 merged (a baseline exists). First read S22's diff when it lands: skip each
task S22 already did, then verify that with the probe.

| # | Task | Files | Test first | Expected | Commit |
|---|---|---|---|---|---|
| P1.1 | Ask and run the term job in the same pass (move the `term_due` ask above `:2075`, or snapshot synchronously: vt feed + HTML is 0.44 ms [M]) | `gui/app.rs` | unit test on `Bg` sequencing: one wake -> spawn in the same pass | pty->paint p50 -1 wake interval | 1 |
| P1.2 | No 40 ms floor for terminal-only passes. Cap them at 1 pass per refresh interval (min 8 ms); keep the floor for other passes | `gui/app.rs:2573-2579` (+ tests near `:4719`) | test of the new gap function: term-only vs other; idle stays idle | -40 to -80 ms [E]; idle CPU and switches/s gates unchanged | 2 |
| P1.3 | <= 1 redraw per vsync: count redraws/s in the probe | `perf.rs`, `vendor/blitz-shell/src/window.rs` | probe: redraws/s <= refresh rate under flood | no double repaint (S22's finding) | 3 |
| P1.4 | Renderer: present mode option (`NEIL_PRESENT=fifo|mailbox`, Mailbox where supported, else AutoVsync) at `window_renderer.rs:302`; replace `poll(wait_indefinitely)` at `:488` with a non-blocking poll and at most 1 frame in flight | `vendor/anyrender_vello_gpu/src/wgpu/window_renderer.rs`, `PATCH.md` | ui-shots unchanged; latency probe before/after | <= 1 frame less on the owner GPU | 4 |
| P1.5 | DEC 2026: track `?2026h/l`; DECRQM reports 1/2 instead of 0; `VtEngine::sync_held()`; the UI asks no snapshot while it is held; time-out 150 ms [U: other terminals use 100 ms-1 s] | `crates/neil-vt/src/{modes,queries,engine,vt100_engine,ghostty_engine}.rs` | update tests `queries.rs:616` and `:654` first (expect `?2026;2$y`); new tests for hold, release, time-out | claude stops tearing frames | 5 |

Exit gates: common gates, plus `latency-probe.sh` budgets in the perf job (step added to job
"desktop probe"). Initial budgets: the measured value x 1.5, as in PLAN 11.2.
Perf target: llvmpipe (CI) PTY->paint p50 <= 60 ms, p95 <= 100 ms (from 135/160 [S22]).
Owner GPU: PTY->paint p50 <= 25 ms, key->paint p95 <= 40 ms [E targets].
Size budget: <= +16,384 B.
Risks: a lower floor raises idle CPU and switches/s (gates 0.75 % and 14/s). Mailbox is not
available on every backend (falls back to AutoVsync). A wrong DEC 2026 time-out freezes the pane.
Rollback: each task is one commit; P1.4 has an env switch; P1.5 can report mode 2026 as unset again.

### P2: wgpu cell-grid widget behind a flag

Goal: a production terminal grid as a `blitz_dom::Widget` drawing into its own texture
on the renderer's device. The design is the one in [02 sec. 3](02-evaluation.md#3-decisive-spike-1-terminal-inside-a-realistic-window).
Owner: opus-class session (renderer, text). Sonnet-class for P2.8 baselines. Effort 5-8 pw [E].
Entry: P0.3 says "go"; size headroom >= 150,000 B (CI) left after P0.5; P1 merged.

| # | Task | Files | Test first | Expected | Commit |
|---|---|---|---|---|---|
| P2.1 | Cell snapshot `GridSnap` (cells, row hashes, cursor + style, wide flags, link ids, generation) from `for_row_cells`; `TermSnap` gets `grid` | `crates/neil-vt/src/screen.rs`, `crates/neil-ui/src/model.rs:864` | neil-vt test: text of the `GridSnap` == `row_text` for each row | built off the UI thread in the term job | 1 |
| P2.2 | Widget skeleton: texture registration, `Paint::Resource`, `<object data>` (not `<canvas>`, which animates every frame [R]), `requires_redraw` false, redraw on a new snapshot | `crates/neil-ui/src/gui/term_grid/{mod,pipeline}.rs`, `shader.wgsl`; feature `term-grid` | headless test: widget attaches, paint returns 1 resource rect | ASCII grid on screen behind `NEIL_TERM=grid` | 2 |
| P2.3 | Glyphs: skrifa raster (already linked via parley; no fontdue), R8 atlas + RGBA emoji atlas, atlas in device px (`scale` from `paint`), fontique fallback, harfrust only for non-ASCII clusters | `term_grid/{atlas,shape}.rs` | golden test: atlas slot for a glyph set at scale 1 and 2 | wide chars, CJK, emoji, combining marks | 3-4 |
| P2.4 | Cell features: cursor styles, bold/dim/italic/inverse, underline variants, strike, OSC 8 links (hover + click via `handle_event`), scrollback `back`, find highlight | `term_grid/*.rs`, `gui/stage_hosted.rs` | per-feature shots in the harness at 1x and 2x | parity with the DOM path | 5-7 |
| P2.5 | Own selection: pointer -> cell, highlight in the instance build, copy from vt text through the existing clipboard path | `term_grid/select.rs`, `gui/terminal.rs` | unit tests for cell mapping and wide-char edges | copy works; Blitz selection no longer covers the terminal | 8 |
| P2.6 | A11y mirror: visually hidden DOM subtree `role=log`, row text, throttled to <= 4 Hz [E]; replaces the `role: "log"` div content at `stage_hosted.rs:93,100` | `gui/stage_hosted.rs`, `gui/roles_tests.rs` | roles test: the log node holds the rows' text; measure mirror CPU per update | <= 1 ms per update (K-a11y) | 9 |
| P2.7 | Resize, scale change, suspend: texture re-create, old `ResourceId` unregistered; adapter type check (`gui/gpu.rs`): on CPU adapters default to `paint` until P3 (sec. 2.2) | `term_grid/mod.rs`, `gui/gpu.rs` | xdotool resize loop 50x, `WINIT_X11_SCALE_FACTOR=2`, minimise/restore; no wgpu validation error | robust | 10 |
| P2.8 | Baselines: shots with a terminal (stage sections, e.g. 302-308, 320-335, 346, 399) re-baselined **once**, in the commit that makes `grid` the default; never while the flag is off | `docs/screenshots/*.png` | `CHECK=1` before the flip shows only terminal shots differ | 1 re-baseline commit | 11 |
| P2.9 | Terminal-only frame counter (widget redraw with no vdom mutation) in the probe, for the P3 entry | `perf.rs`, `term_grid/mod.rs` | counter test | share known per workload | 12 |

IME: none today, none after P2. The widget reports its cursor cell rect so that a later IME
task can call winit `set_ime_cursor_area`. That task is not planned here (Q4).
Exit gates: common gates; in the harness, `HYBRID=grid` with production features is still
>= 2x better than `HYBRID=s22` on flood; in the app, stage-probe `paint_us` p50 at 1 pane
is <= 0.5 x the S22 widget value; roles tests green; manual check on macOS and Windows
(owner, or a CI run of the release-build matrix plus one screenshot per OS).
Perf target: harness flood <= 4.5 ms and typing <= 4.5 ms main-thread CPU (spike 3.8-4.1 /
4.14 [M]); owner GPU terminal frame CPU <= 2 ms; PTY->paint p50 <= 20 ms [E].
Size budget: <= +98,304 B (spike +58,560 B with fontdue [M]; skrifa reuse removes fontdue;
the production features add code) [E].
Risks: shaping/fallback parity with parley; emoji atlas size; DPI rounding of the cell pitch
(9 px vs 8.4 px in the spike [M]); the mirror's DOM cost.
Rollback: `NEIL_TERM=paint` at runtime; build without `term-grid`; revert the baseline commit.

### P3: retained frame for terminal-only frames

Goal: on a frame where only the terminal changed, skip Blitz paint and vello. Draw the dirty
grid rows into a persistent frame texture, then blit and present.
Owner: opus-class session (vendored renderer and shell). Effort 2-4 pw plus ~0.5-1 pw per
upstream bump [E].
Entry: P2 is the default; the P2.9 counter shows >= 60 % terminal-only frames [E threshold]
in a recorded claude session (P0.6 `stream` + `spinner`); **and** either the owner GPU paint
probe shows the chrome repaint >= 1.5 ms per frame, or the owner uses software GL. Otherwise
skip P3 and record why.

| # | Task | Files | Test first | Expected | Commit |
|---|---|---|---|---|---|
| P3.0 | Spike (2 days): how blitz-shell knows "DOM unchanged since the last paint" (no mutation, hover, animation, scroll) | `vendor/blitz-shell/src/window.rs` | written finding | yes/no; if no, check upstream damage work and stop | 1 |
| P3.1 | `render_retained`: persistent texture (`TextureConfiguration`, already supported [R]), blit to the swapchain | `vendor/anyrender_vello_gpu/src/wgpu/window_renderer.rs`, `PATCH.md` | ui-shots with `NEIL_RETAINED=1` equal to `=0` within budget | 0.97-1.00 ms flood in the harness [M] | 2 |
| P3.2 | Invalidation: resize, scale, suspend, surface lost, theme change, zoom (`set_renderer_zoom`) -> full frame | same + `vendor/blitz-shell/src/window.rs` | xdotool resize/minimise loop with shots; theme toggle shot | no stale pixels | 3 |
| P3.3 | Damage: draw dirty rows only into the kept frame | `term_grid/pipeline.rs` | llvmpipe process CPU typing | 28-30 ms/frame on llvmpipe [M] | 4 |
| P3.4 | Upstream: open a Blitz issue for paint damage; link it from `PATCH.md` | none in the repo | n/a | a way to drop the patch later | - |

Exit gates: common gates; ui-shots run twice (`NEIL_RETAINED=0` and `1`); 50x resize test.
Perf target: harness terminal-only frame <= 1.5 ms (flood) and <= 1.0 ms (typing + damage)
main-thread CPU; llvmpipe process CPU typing <= 35 ms/frame; owner GPU terminal-only frame
<= 0.6 ms [E].
Size budget: <= +16,384 B.
Risks: wrong "terminal-only" detection gives stale chrome. Every anyrender/vello bump needs
a rebase (K-retained).
Rollback: `NEIL_RETAINED=0` (the default until the gates pass); revert the vendor commits.

### P4: lists and lenses (only on demand)

Entry: on the owner GPU, the sessions lens with `NEIL_DEMO_FLEET=2000` shows scroll paint p95
> 8.3 ms, or the perf job's demo-2000 budgets fail. Default: **not run**. The spike says
6.34 ms main-thread CPU on llvmpipe [M] ([02 sec. 4](02-evaluation.md#4-decisive-spike-2-2000-session-list-scroll)).
Owner: sonnet-class session. Effort 1-3 pw [E]. Tasks: fewer nodes per row, wider paging, then
the retained path for list-only frames, all inside Blitz. Size budget <= +65,536 B.
Rollback: per commit.

### P5: re-evaluation checkpoint

Goal: check every kill criterion (sec. 3) with probe numbers, and decide: stay, or run an egui
one-view slice spike (sessions lens + terminal) before any switch.
Owner: fresh opus-class session, not one that wrote P1-P3. Effort 0.5 pw [E].
Entry: P2 merged (P3 merged or skipped with a reason), or P0.3 said "stop".
Output: `docs/design/native/05-checkpoint.md` with the owner GPU numbers. Size budget: 0.

## 5. Phase summary

| Phase | Owner / model | Effort [E] | Perf target (how) | Size budget (CI B) | Entry gate |
|---|---|---|---|---|---|
| P0 measure + unblock | opus (probe, harness), sonnet (scripts) | 2-3 pw | baseline only (`latency-probe.sh`, stage-probe `paint_us`, `HYBRID=s22`) | net <= -350,000 | none |
| P1 latency in Blitz | opus (loop, renderer), sonnet (DEC 2026) | 1-2 pw | llvmpipe PTY->paint p50 <= 60 / p95 <= 100 ms; owner GPU p50 <= 25, key p95 <= 40 ms | <= +16,384 | P0.1, P0.2 merged |
| P2 grid widget | opus; sonnet for baselines | 5-8 pw | harness <= 4.5 ms flood/typing; app paint p50 <= 0.5 x S22; owner GPU PTY->paint p50 <= 20 ms | <= +98,304 | P0.3 "go" (>= 2x and >= 3 ms vs real S22), headroom >= 150,000 |
| P3 retained frame | opus | 2-4 pw | harness <= 1.5 / 1.0 ms; llvmpipe typing process CPU <= 35 ms | <= +16,384 | >= 60 % terminal-only frames, chrome >= 1.5 ms or software GL |
| P4 lists | sonnet | 0 (default) / 1-3 pw | owner GPU lens scroll p95 <= 8.3 ms | <= +65,536 | owner GPU p95 > 8.3 ms |
| P5 checkpoint | fresh opus | 0.5 pw | kill criteria, sec. 3 | 0 | P2 done or P0.3 "stop" |

Total 10.5-17.5 pw [E], against 20-34 pw (egui) or 35-60 pw (hand-rolled) for a switch that
also needs P0 and P1 [E]. A fresh review session (opus-class) runs at the end of every phase.

## 6. Open questions for the owner

| # | Question | Default if unanswered |
|---|---|---|
| Q1 | Your machine: OS, GPU, display refresh rate, compositor (Wayland/X11)? Can you run `spikes/run.sh` and `latency-probe.sh NO_XVFB=1` once (~30 min)? | Linux, discrete GPU, 60 Hz. P2 goes ahead on the harness result alone, and the grey zone counts as "stop". |
| Q2 | If the parser removal gives less than 350,000 B, may the size gate rise by up to 512 KiB for P2? | No. P2 waits for headroom from other size work. |
| Q3 | Is a terminal a11y mirror that updates at most 4 times a second acceptable? | Yes, 250 ms throttle; screen readers get the rows after a pause. |
| Q4 | IME stays absent through P3 (as today). Accept, or plan a P2.10 for the IME cursor area + preedit? | Accept; IME is a separate item after P3. |
| Q5 | Ligatures in the terminal grid (ghostty has them; the DOM path shapes with parley)? | Off in v1; harfrust only for clusters that need it. |

## 7. Where this differs from round 2

- **Size relief is P0, not part of P2.** S22's own widget (+86,112 B as modelled [M]) does not
  fit ~47 KB of headroom [S22] either. The parser removal is a prerequisite for S22, not only
  for the grid.
- **The DOM baseline is worse at the PR head** than round 2 measured. `a83b0ed` re-parses the
  whole grid as one inner HTML [R]. Not measured, but it adds parse work on every update.
- **P2 alone is a regression on software GL.** llvmpipe process CPU is 142-157 ms (grid) vs
  127 (parley model) and 103-108 (DOM) [M]. Round 2 scored throughput on main-thread CPU only.
  Hence the CPU-adapter default in P2.7.
- **CI cannot see paint.** The stage-probe frame gate times only the `App` body (F8), so P0.2
  comes before any renderer work.
- **Ranking kept, scoring nuance.** Once pacing is fixed, B, C and E differ by < 4 ms per frame
  against a >= 16.7 ms frame. "Latency" should score them alike, which widens C's lead over E.
  C stays the end state, but P3 is conditional on measured terminal-only frames, not assumed.
- Round 2's pacing line numbers were "not re-checked". They are checked now (F1), and they hold.
