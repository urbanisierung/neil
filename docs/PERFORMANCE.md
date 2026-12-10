# Performance

Neil is a native app: it must start fast, cost nothing when idle and stay small with many
sessions. This page gives the budgets, how to measure them, and the latest results.
Per-operation criterion benches and their budgets are in [BENCHMARKS.md](BENCHMARKS.md).

## Budgets

| What | Budget | Gate |
|---|---|---|
| Start to the first frame with data (Xvfb, software Vulkan) | 1000 ms empty, 2000 ms with 2000 sessions on CI; target < 300 ms on a desktop GPU | `perf.yml` desktop probe |
| Idle CPU, window open, nothing happening | 0.5 % on CI (llvmpipe; a floor, see below) | desktop probe |
| Context switches per second, idle | 5 (a floor) | desktop probe |
| Idle, demo fleet of 2000 sessions (CPU / switches/s / RSS) | 1.8 % / 40 / 387 MB (empty: 0.75 % / 14 / 321 MB) | desktop probe (demo steps) |
| Board read change test at 2000 sessions (1 Hz) | 500 µs | `neil-ui` budgets bench |
| RSS, idle | 300 MB | desktop probe |
| Release binary | 60 MiB | desktop probe |
| Frame view-model at 2000 sessions | 2 ms | `neil-ui` budgets bench |
| `probe` of one 50x200 terminal (per tick) | 3 ms | `neil-vt` budgets |
| `render_html` 50x200 / feed 4 KiB + generation | 10 / 4 ms | `neil-vt` budgets |
| `history_lines` (2000 lines) / `scrollback_view(500)` | 10 / 3 ms | `neil-vt` budgets |
| Board read (`unread_count` x2000) | 150 ms | `neil-storage` budgets |
| Watchdog tick, 50 live sessions | 100 ms | `neil-orchestrator` tick bench |
| Last PTY byte → `notify.sent`, p95 (fake backend) | 500 ms | `neil-orchestrator` tick bench |
| Heartbeat delay on the shared runtime while the write lock is held, p99 | 5 ms | `neil-orchestrator` heartbeat bench |

The desktop probe takes ~15 min, so it runs on pushes to `main`, nightly, on demand, on
PRs labelled `perf` and on PRs that change `apps/` or `crates/neil-ui/` (not on every PR).
Its budgets are the measured baseline x 1.5 (PLAN 11.2; numbers in
[BENCHMARKS.md](BENCHMARKS.md#desktop-probe)), so a 1.5x regression fails. Where 1.5x of a
near-zero baseline is below what a shared runner reaches by noise alone (idle CPU and
switches of the empty window), a floor stands instead, with its reason in `perf.yml`. The
first-frame budgets are the agreed 1000 ms / 2000 ms. `perf-probe.sh` prints each median
with its budget and ratio. The criterion diff on each PR (`critcmp`, >10 %) reports the
small ones.

## Terminal UI budgets (TUI plan 0.12 / 0.13)

The TUI (`crates/neil-tui`, [plan](design/tui/03-plan.md), budgets from
[E7](design/tui/02-evaluation.md#e7-budgets-and-gates)) is gated by `perf.yml` job
`tui-probe` (`scripts/tui_probe.py`: `neil demo` in a PTY) and the criterion bench
`crates/neil-tui/benches/frame.rs` (`bench.yml`, `BUDGETS_MS`).

| What | Budget | Measured (4-core container, release) | Gate |
|---|---|---|---|
| Key -> flushed frame bytes inside neil, 200x60, p99 | 1.5 ms | 0.9-1.5 ms (p50 0.51-0.58) | probe (`NEIL_TUI_STATS`) |
| Same, 80x24, p99 | 1.5 ms | 0.78 ms (p50 0.24) | probe |
| Key -> first byte through the PTY, p99 | 4 ms | 1.6-2.2 ms; the probe alone (trivial echo program) 1.8 ms | probe |
| First frame, `neil demo` | 150 ms | 52-60 ms | probe |
| First frame, `neil demo` with 2000 sessions (seeding included) | 1100 ms | 520-750 ms | probe |
| Idle CPU / context switches per s | 0.75 % / 14 | 0.00 % / 2.0-2.3 (the input reader's 500 ms poll; the loop thread: 0) | probe |
| RSS | 120 MB | 23 MB; 31 MB with 2000 sessions | probe |
| Bytes per frame, one-row move | 8 KiB | 460 B at 200x60, 302 B at 80x24 | probe |
| Release binary, `tui,web,keychain,plugins,os-notify` | 20,971,520 B | 20,402,312 B | `size-gate.sh` |
| `tui/key_to_buffer_10k` / `_100k` (criterion median) | 1.0 / 1.5 ms | 0.28 / 0.28 ms | bench |
| `tui/key_to_bytes_10k` | 1.5 ms | 0.44 ms | bench |
| `tui/view_build` (2000 sessions) | 0.2 ms | 0.8 us | bench |

Notes:

- Key latency is measured inside the binary (from the key's arrival on the loop thread to
  the flushed frame) because the PTY path cannot resolve 1.5 ms: the probe with a program
  that echoes at once already shows 1.8 ms p99. The PTY round trip keeps its own budget.
- 100k rows cost what 10k rows cost (O(viewport)); a unit test holds that within 1.5x.
- The probe's self-tests: a 5 ms sleep in every view build fails it
  (`NEIL_TUI_INJECT_VIEW_SLEEP_MS`), and the size gate fails on a padded binary.
- These budgets are the E7 values. Task 0.13 re-bases each to the CI runner's measurement
  x 1.5 where that is lower, once, and they are never raised. The GUI's desktop probe and
  its 48,758,784 B gate stay until the cutover (phase 5).

## Rules

- **Zero work when idle.** No fixed-period timers. Wait on an event (bus, PTY output,
  input, a job finishing) or sleep until the next real deadline.
- **Write a signal only when its value changed.** Any `.write()` / `.set()` marks the
  window dirty, and Blitz then repaints all of it. A clock or countdown that nobody sees is
  kept outside signals (or reduced on a copy and written only when the shown part moved).
- **Back off when nobody looks.** Background pollers wait with `neil_core::activity::sleep`:
  base period while the window is focused, 4x unfocused, 20x hidden; they run at once when
  the window comes back.
- **Nothing blocks the UI thread.** Database and registry reads run on blocking threads
  (`Bg` jobs in `gui/app.rs`); the UI takes the result when it is ready.
- **No allocation per cell or per row in hot paths.** `Cell.ch` is an inline `SmolStr`;
  row text is read in one pass; history views never clone the scrollback.
- **Re-render only on change.** Terminal HTML is cached by (engine, generation, size).
  Blitz repaints the whole window on every redraw (it has no paint damage tracking), so
  each needless signal write costs a full frame.

## How to measure

```sh
# Criterion benches and budgets (see BENCHMARKS.md)
cargo bench -p neil-vt --bench budgets
cargo bench -p neil-vt --bench vt -- 50x200 --save-baseline before   # then --baseline before

# The real window: start, idle CPU, context switches, RSS (needs xvfb-run)
cargo build --release -p neil-desktop --features gui
IDLE_SECS=30 RUNS=3 scripts/perf-probe.sh target/release/neil
```

`NEIL_PERF=1` makes the app print `neil-perf first-frame <ms>` once: the time from process
start (`/proc/self/stat`) to the first committed render that shows the window's first board
read (an empty data dir reads nothing, and that
read counts too). The hook is `perf::FirstFrame` in `neil-ui`: the first applied read flips
it and forces one render, the effect after that render reports; without `NEIL_PERF` it is
one atomic load per board read and nothing per frame. The window's very first render, often
before any read, prints `neil-perf first-paint <ms>` (the old meaning of `first-frame`).
`NEIL_PERF_EXIT=1` exits right after `first-frame`. The probe runs each
start in a fresh, isolated `HOME`/XDG tree, so it reads no real config, database or token.

With `NEIL_PERF=1` every start step also prints `neil-perf span <name> <ms> at <ms>`: the
time the step took and the time since process start (`exec`, `login-path`, `runtime`,
`config`, `gpu-backend`, `preflight`, `wire`, `watchers`, `plugins`, `workflows`, `hub`,
then the window's `first-paint` and `first-frame`; `recover`, `first-read` and `deferred`
come from background tasks). Measured 2026-12-09 (4 cores, Xvfb + llvmpipe): everything before `hub` takes
55-80 ms on an empty home and 50-70 ms on a 2,000-session database; the window toolkit
takes the rest of the 600-720 ms to the first frame. What the first frame does not need
(update check, web surface, sources, subscriptions, workflow scheduler) starts 250 ms after
the window's first board read (`first-read`), and start-up recovery runs beside the window.
`neil demo` prints `demo-seed` and `demo-ready` instead: building its fleet is part of that
run's number, not of a real start.

Per-thread idle cost (which thread wakes):

```sh
P=$(pgrep -nx neil); for t in /proc/$P/task/*; do
  echo "$(cat $t/comm) $(awk '{print $14+$15}' $t/stat)"; done   # twice, 20 s apart
```

Syscalls while idle: `strace -f -c -p $(pgrep -nx neil)` for 10 s.

## Results

Linux container, 4 cores, Xvfb with llvmpipe (software rendering), release build. Medians.

### Terminal engine (criterion, quick profile)

| Bench | Before | After | Change |
|---|---|---|---|
| `vt/read_50x200_with_scrollback/history_lines` | 13.5 ms | 2.23 ms | -82 % |
| `vt/read_50x200_with_scrollback/scrollback_view_500` | 907 µs | 530 µs | -44 % |
| `vt/read_50x200_with_scrollback/screen_text` | 243 µs | 57 µs | -76 % |
| `vt/probe/probe_busy_screen_50x200` | 283 µs | 88 µs | -68 % |
| `vt/read_50x200_with_scrollback/render_html` | 524 µs | 561 µs | noise (bound by vt100 cell lookup) |
| feed 4 KiB warm (budgets, incl. screen digest) | 156 µs | 107 µs (digest once per read) | -31 % |

### Storage (criterion, 2000 sessions, 100k events)

| Bench | Before | After | Change |
|---|---|---|---|
| `unread_count_one` | 17.5 µs | 3.9 µs | -78 % |
| `unread_count_all_2000` | 35.6 ms | 7.6 ms | -79 % |

### Watchdog tick and detection latency (`cargo bench -p neil-orchestrator --bench tick`)

Fake backend, 4 shared cores, release build. The latency is from the push of an ask's last
byte to the desktop bridge taking the notification (`notify.sent`).

| What | Baseline (5 s tick only, 2026-12-08) | With the quiet-edge probe |
|---|---|---|
| tick, 1 session (quiet / with new output) | 0.16 / 0.17 ms | 0.26 / 0.25 ms |
| tick, 10 sessions | 1.7 / 1.7 ms | 1.7 / 1.7 ms |
| tick, 50 sessions | 8.2 / 8.4 ms | 6.9 / 7.8 ms |
| last PTY byte → `notify.sent` | p50 ~4 s, p95 ~5 s, max ~5 s (8 asks) | p50 203 ms, p95 291 ms, max 363 ms (20 asks) |

A session's screen is read 200 ms after its output stops (at most twice a second per
session); the 5 s tick is the safety net. A finished turn is reported after the input box
sat idle for 0.7 s (was two ticks, 5-10 s).

### Runtime isolation (`cargo bench -p neil-orchestrator --bench heartbeat`)

The orchestrator's loops run on their own thread (`neil-orch`) with a current-thread
runtime, so a database write that waits for another process's lock never holds one of the
shared runtime's two workers. The bench holds the write lock for 4 s from a second
connection while every session asks and one write waits on a shared worker; a heartbeat
task (1 ms sleep) on the shared runtime measures how late it wakes. 4 shared cores, release
build, 2026-12-09.

| Loops on | p50 | p99 | max |
|---|---|---|---|
| own thread (the app) | 1.1 ms | 1.3 ms | 4.6 ms |
| shared runtime (before) | 1.1 ms | 2.8 ms | 6.0 s (both workers held; 237 beats instead of 1895) |

### Session shells (`crates/neil-backend/tests/idle_shells_probe.rs`)

Gate for session terminals (docs/SHELLS.md): 4 sessions x 4 idle bash shells with the
history hooks, each drained by a task as in the GUI, against the same window with no
shells. 10 s each, this container:

| Metric | No shells | 16 shells |
|---|---|---|
| Idle CPU (process) | 0.00 % | 0.00 % |
| Context switches/s (all threads) | 0.5 | 0.5 |

The OSC 633 scanner runs only on manual shells: 1 MiB of output in ~0.5 ms
(`vt/shellmarks/scan_1MiB`, budget 5 ms). Scrollback stays at 2000 lines (D6): no
measurable idle cost.

### Desktop window (`scripts/perf-probe.sh`)

Event-driven redraw (this round). `IDLE_SECS=20 RUNS=3`, fresh HOME, window unfocused
(Xvfb has no window manager). Same container, same build flags.

| Metric | Before | After |
|---|---|---|
| Idle CPU (20 s, llvmpipe) | 5.35 % | 0.15 % |
| Context switches/s, idle | 84 | 15 |
| Frames presented while idle | ~1/s (full window) | 0 |
| RSS idle | 193.2 MB | 193.7 MB |
| First frame, warm | 780 ms | 770 ms |
| Threads | 31 | 32 (the config file watcher) |

Per thread after (wakeups/s, idle): Mesa's X11 WSI thread ~7.5 (outside Neil), main thread
~5 and one runtime worker ~5.5 (the 1 Hz loop pass and its board read), every other thread
< 1.5. The llvmpipe raster threads no longer wake at all.

What changed:

- **The repaint:** the setup shell fed a clock tick into its signal every second, so the
  whole window repainted once per second (and the UI loop polled every 40 ms while
  focused). The tick is now reduced on a copy and written only when the toast, the undo
  window or a re-check changed.
- **The UI loop** (`gui/app.rs`) has no fixed period. It sleeps until a bus event, terminal
  output for the shown pane (`neil_core::activity::output`), a UI state change (an effect),
  a finished background read, a window event (focus, occlusion, size) or the next real
  deadline (toast, moved-row and jump countdowns, debounces), with a 1 Hz fallback (4 Hz
  while a live session is shown). Terminal reads happen only on output, a change of session
  or scroll, or the fallback. Passes are at most one per 40 ms, so a flood never spins it.
- **Background threads:** the config watch uses file events (`notify`, on the config
  directories) with a 30 s fallback poll instead of reading the files every second. Feed
  (15 s), ledger limits/ingest (20/60 s) and the PR poll (5 min) back off while the window is
  unfocused or hidden.

Earlier round (allocation and storage work), for reference:

| Metric | Before | After |
|---|---|---|
| Binary size | 42.7 MiB | 42.9 MiB |
| First frame, cold (after drop_caches) | 1080 ms | not re-measured |
| RSS idle / 50 / 500 sessions | 191.6 / 193.9 / 200.3 MB (~16 KB/session) | 189.8 MB idle |

### Terminal HTML (vt100 row access)

`vt100`'s `Screen::cell(row, col)` walked the row iterator from the top for every cell, so
`render_html` was O(rows² x cols). Neil now uses a vendored copy of vt100 0.18.1
(`vendor/vt100`, MIT, attribution kept) with one small upstreamable change: `Grid::visible_row`
indexes the row directly (`vendor/vt100/PATCH.md`). `VtEngine::for_row_cells` gives a borrowed
view of each cell of a row, so `render_html` no longer allocates per cell or looks a cell up
twice for wide characters.

| Bench (criterion, `--measurement-time 3`) | Before | After | Change |
|---|---|---|---|
| `vt/read_50x200_with_scrollback/render_html` | 592 µs | 171 µs | -71 % (3.5x) |
| `vt/render_html_120x400` | 2.70 ms | 0.71 ms | -74 % (3.8x) |

## Open items, ranked by impact / effort

The December 2026 round (idle work with a big fleet, plugin ticker, output pump, board
read) and its open items: [design/perf-2026-12.md](design/perf-2026-12.md).


1. **Upstream the vt100 patch** (`vendor/vt100/PATCH.md`) and drop the vendored copy.
2. **The 1 Hz fallback pass** (board read for PR trackers and ages, deep links, setup clock)
   could become event-driven too; it costs ~2 wakeups/s and no repaint.
3. ~~Live-session pump~~: done (perf-2026-12: backends unpark the pump).
4. **Throughput under an output flood:** feed is ~45 MB/s (1 MiB in 22 ms), bound by the
   vt100 parser. Coalesce redraws to one per frame (already: the generation digest is read
   once per frame) and honour synchronized output (mode 2026).
5. **Startup:** 140 failed `openat` calls for optional config files; font enumeration and
   GPU init are not measured separately yet.

## Prior art that applies

- Idle discipline: winit `ControlFlow::Wait`, redraw only on request; Alacritty bounds the
  cursor blink with a timeout ([scheduler.rs](https://raw.githubusercontent.com/alacritty/alacritty/master/alacritty/src/scheduler.rs)).
- Damage tracking: Alacritty tracks damaged lines
  ([damage.rs](https://docs.rs/crate/alacritty/0.17.0/source/src/display/damage.rs)).
  Blitz has none at paint level
  ([window.rs](https://raw.githubusercontent.com/DioxusLabs/blitz/main/packages/blitz-shell/src/window.rs)),
  so the lever in Neil is a small DOM and no needless re-renders.
- Shaping and glyph caches: Zed caches shaped lines across frames and uses a GPU atlas
  ([zed.dev/blog/videogame](https://zed.dev/blog/videogame)); Stylo and Taffy already cache
  styles and layout per node, so keep unchanged nodes unchanged.
- Floods: Ghostty and others honour synchronized output
  ([ghostty docs](https://ghostty.org/docs/help/synchronized-output)).
- Startup: shader compilation dominated Vello start in one measurement
  ([vello#485](https://github.com/linebender/vello/issues/485)); bundling fonts avoids
  system font enumeration.

## Not verified here

- The focused-window case: Xvfb has no window manager, so the probe window is never
  focused. The loop code is the same either way now (no 40 ms period while focused), but
  this was not measured with focus.
- The `notify` config watcher on macOS (FSEvents) and Windows; the 30 s fallback covers a
  watcher that does not start.
- Frame time and keypress-to-paint latency: no input injector in the container
  (no `xdotool`). Under llvmpipe these numbers would not represent a GPU desktop anyway.
- Allocations per frame: not measured with dhat/heaptrack (heaptrack is not installed);
  the per-cell allocation in `render_html` was removed by construction (`SmolStr`).
- macOS and Windows: not measured.
