# Performance

Neil is a native app: it must start fast, cost nothing when idle and stay small with many
sessions. This page gives the budgets, how to measure them, and the latest results.
Per-operation criterion benches and their budgets are in [BENCHMARKS.md](BENCHMARKS.md).

## Budgets

| What | Budget | Gate |
|---|---|---|
| Start to first frame (Xvfb, software Vulkan) | 3 s on CI, target < 300 ms on a desktop GPU | `bench.yml` desktop probe |
| Idle CPU, window open, nothing happening | 15 % on CI (llvmpipe), target < 0.5 % | desktop probe |
| Context switches per second, idle | 400 | desktop probe |
| RSS, idle | 400 MB | desktop probe |
| Release binary | 60 MiB | desktop probe |
| Frame view-model at 2000 sessions | 2 ms | `neil-ui` budgets bench |
| `probe` of one 50x200 terminal (per tick) | 3 ms | `neil-vt` budgets |
| `render_html` 50x200 / feed 4 KiB + generation | 10 / 4 ms | `neil-vt` budgets |
| `history_lines` (2000 lines) / `scrollback_view(500)` | 10 / 3 ms | `neil-vt` budgets |
| Board read (`unread_count` x2000) | 150 ms | `neil-storage` budgets |

CI budgets sit 3-5x above the baseline so a shared runner does not flake. They catch an
order-of-magnitude regression (a busy loop, a leak, a blocking start), not 10 %. The
criterion diff on each PR (`critcmp`, >10 %) reports the small ones.

## Rules

- **Zero work when idle.** No fixed-period timers. Wait on an event (bus, PTY output,
  input, a job finishing) or sleep until the next real deadline.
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

`NEIL_PERF=1` makes the app print `neil-perf first-frame <ms>` once, at the first committed
render (from process start). `NEIL_PERF_EXIT=1` exits right after. The probe runs each
start in a fresh, isolated `HOME`/XDG tree, so it reads no real config, database or token.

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

### Desktop window (`scripts/perf-probe.sh`)

| Metric | Before | After |
|---|---|---|
| Binary size | 42.7 MiB | 42.9 MiB |
| First frame, warm (fresh HOME, includes DB creation) | 630 ms | 600 ms |
| First frame, cold (after drop_caches) | 1080 ms | not re-measured |
| Idle CPU (30 s, focused, llvmpipe) | 4.17 % | 4.23 % |
| Context switches/s, idle | 94 | 81 |
| RSS idle / 50 / 500 sessions | 191.6 / 193.9 / 200.3 MB (~16 KB/session) | 189.8 MB idle |
| Threads | 31 | 31 |

The idle CPU is almost all llvmpipe raster threads: the window still presents about 20
frames per second while idle and focused (the swapchain thread switches ~20 times/s).
Blitz only redraws on request, so a signal written on each 40 ms UI-loop pass is the
likely cause. This is the largest open item (see below).

## Open items, ranked by impact / effort

1. **Idle repaint at ~20 fps while focused.** Find the per-pass signal write in the UI
   loop (`gui/app.rs`) and make it conditional; then the loop can wait on events instead
   of a 40 ms period. Expected: idle CPU near 0, context switches < 20/s.
2. **Per-cell lookup in vt100.** `Screen::cell(row, col)` walks the row iterator from the
   top on each call; `render_html` spends most of its time there. A row accessor (upstream
   patch or a fork) would cut it ~3x.
3. **Remaining periodic threads:** config watch reads the files every second
   (`apps/neil-desktop/src/main.rs`), hub feed signature every 15 s, ledger limits/ingest
   every 20/60 s, PR poll every 5 min. Make them event-driven, or pause them while the
   window is hidden.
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

- Frame time and keypress-to-paint latency: no input injector in the container
  (no `xdotool`). Under llvmpipe these numbers would not represent a GPU desktop anyway.
- Allocations per frame: not measured with dhat/heaptrack (heaptrack is not installed);
  the per-cell allocation in `render_html` was removed by construction (`SmolStr`).
- macOS and Windows: not measured.
