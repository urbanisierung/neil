# Benchmarks

Criterion benches for the hot paths, per-op budgets that fail when exceeded, and a CI job
that diffs every PR against its base. Start time, idle cost and memory of the real window are in
[PERFORMANCE.md](PERFORMANCE.md).

## Run

```sh
cargo bench --no-run                              # compile all benches (a gate)
cargo bench -p neil-ui --bench ui                 # one crate / bench
cargo bench -p neil-ui --bench ui -- fleet        # filter by name
cargo bench --workspace --bench vt --bench board --bench rules --bench storage --bench ui \
  -- --warm-up-time 1 --measurement-time 2 --sample-size 20   # quick profile (as on PRs)
cargo bench -p neil-vt --bench budgets            # budget check (also neil-storage, neil-ui, neil-plugin)
```

Compare two states locally with [critcmp](https://github.com/BurntSushi/critcmp):

```sh
git checkout main  && cargo bench ... -- --save-baseline base
git checkout mybranch && cargo bench ... -- --save-baseline pr
critcmp base pr --threshold 10
```

Do not pass `--benches` to `cargo bench --workspace`: it also runs the libs' default test
harness, which rejects criterion flags. Name the benches with `--bench`.

## What is measured

| Bench (crate) | Covers |
|---|---|
| `vt` (neil-vt) | feed 64 KiB / 1 MiB / warm 4 KiB chunk; `screen_text`, `render_html`, `history_lines`, `scrollback_view` on a 50x200 screen with 2 MiB of scrollback; `probe` and decision `locate` on the real-screen fixtures in `tests/screens`, and on a busy screen |
| `board` (neil-board) | `build` for 20 / 200 / 2000 sessions (groups, trees, sorting, needs-me) |
| `ui` (neil-ui) | per size 20 / 200 / 2000: board build, `fleet_rows_for`, `fleet_window_at`, the full frame (rows + window + annotate), top bar, `visible_ids`, `filter_board`, `fleet_html`; palette `score` and `search` |
| `chart` (neil-ui) | `prepare` (min/max downsampling) of 10k points; `layout` of a 10k-point line and a 3x10k area chart at 900x160 (docs/CHARTS.md) |
| `rules` (neil-rules) | CEL state step per event, attention per session and for 2000, queue, replay of 1000 events, config compile |
| `plugin` (neil-plugin) | plugin host per event: `wants` / `dispatch` with no subscriber, `dispatch` caller side (`try_send`), end-to-end `on-event` round trip (queue hop + wasm call) in batches of 1000 |
| `storage` (neil-storage) | on-disk WAL DB with 2000 sessions and 100k events: `append_event`, `list_sessions`, `events_since`, `recent_events`, `unread_count` (one and for all 2000) |

## Budgets

Each `budgets` bench takes the median of repeated runs and exits non-zero when one is over
its budget. Budgets sit several times above the baseline so noisy shared runners do not
flake; a real regression of an order of magnitude still fails.

| Operation | Budget | Baseline |
|---|---|---|
| Frame view-model at 2000 sessions (rows + window + annotate + top bar) | 2 ms | ~0.5 ms |
| Palette search per keystroke, 2000 sessions | 15 ms | ~1 ms |
| Chart layout, 10k points at 900 px (uncached) | 2 ms | ~0.15 ms |
| `probe` of one 50x200 session (per tick) | 3 ms | ~0.23 ms |
| `screen_text` / `render_html` / warm `feed` of 4 KiB, 50x200 | 2 / 10 / 3 ms | ~0.2 / 0.5 / 0.2 ms |
| `list_sessions`, 2000 sessions | 25 ms | ~1.7 ms |
| `events_since` one session / `unread_count` one session | 2 / 1 ms | ~0.03 / 0.012 ms |
| `unread_count` for all 2000 sessions (board read) | 150 ms | ~33 ms |
| `append_event` | 2 ms | ~0.012 ms |
| Plugin `dispatch`, no subscriber / one subscriber (caller side) | 2 / 20 µs | ~17 / 60 ns |
| Plugin `on-event` end to end per event (queue hop + wasm call) | 200 µs | ~0.6 µs |
| Start with a cached `.cwasm` (1 plugin) | 250 ms | ~1.5 ms |

## Release profile and size

Root `Cargo.toml` `[profile.release]`: `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`,
`debug = 0`, `opt-level = "s"`, and `opt-level = 3` for the hot crates (`neil-vt`, `neil-rules`,
`neil-board`, `neil-storage`, `neil-ui`, `neil-core`, `vt100`, `vte`, `unicode-width`, `regex*`,
`memchr`, `aho-corasick`, `cel-interpreter`, `libsqlite3-sys`). Headless binary
(`cargo build --release -p neil-desktop`, default features), shared 4-core container:

| Profile | Size | Clean build |
|---|---|---|
| none (before, cranelift in) | 58.7 MB | 6.4 min |
| `strip` only | 42.5 MB | |
| thin LTO, cgu 1, strip, opt 3 | 35.6 MB | 6.5 min |
| fat LTO, cgu 1, strip, opt 3 | 34.6 MB | 8 min |
| fat LTO, cgu 1, strip, opt "s" everywhere | 24.3 MB | 9 min |
| fat, cgu 1, strip, opt "s" + opt 3 on hot crates, with `plugin-compile` | 26.5 MB | ~9 min |
| **chosen**: same, default features (no cranelift, D4) | **19.1 MB** | ~6 min |
| December 2026 size pass (one TLS library, one reqwest, GUI dev features off, opt "z" for cold crates): docs/design/size-2026-12.md | **18.86 MB** (GUI release binary 40.67 MB) | |

(Rows 3 to 5 were built before the plugin session removed cranelift from the default build, so they include it; compare them with the 26.5 MB row. The `strip`-only row is from the roadmap baseline.)

Speed: the quick bench profile on the old default release (no LTO, 16 codegen units) against the
chosen profile, same machine, 41 benches: geometric mean 0.82 (faster). `vt` feed 1 MiB
30.8 -> 17 ms, `probe` -10 to -20%, `list_sessions` -5%, rules attention per session -15%.
With the hot crates left at opt "s" `vt` was 15-30% slower than before, so those stay at 3.
Run-to-run noise of the same binary on this shared machine: median 6%, worst 55% (palette
search at 2000). Opt "s" for the rest costs nothing visible in the benches.

### Why `panic` stays "unwind" (decision D5)

`panic = "abort"` was **not** set. Reasons found in the code:

- `neil-rules/src/expr.rs` wraps the CEL parser and the evaluator in `catch_unwind`: a rule
  written by the user that makes `cel-interpreter` panic becomes a rule error, not a crash. With
  abort, one bad expression ends the app.
- `Drop` impls that must run on unwind: `neil-backend` cloud `Host` (kills and waits for the
  helper process), `neil-plugin` `PluginHost` (closes queues and joins worker threads),
  `neil-bridge` `WaiterSlot`, `neil-orchestrator` `Busy`.
- `std::thread` joins that treat a panicked thread as `unwrap_or_default()` (onboarding
  detection, connect, cloud doctor) rely on the panic staying inside its thread.
- Plugin traps (fuel, epoch, wasm trap) are `Result` errors from wasmtime, not panics, and are
  unaffected either way.

Abort would save a few percent of size. Revisit only after the CEL calls are moved to a
sub-process or a panic-free evaluator.

### Plugin compiler (decision D4)

Done by the plugin session (`neil-plugin` feature `compile`, `neil-desktop` feature
`plugin-compile`, helper `neil-plugin-compile`). Size with the chosen profile: **19.1 MB**
without the compiler (default), **26.5 MB** with `--features plugin-compile`: cranelift costs
7.4 MB. Not verified here: that `neil plugin install` works end to end without the compiler.

## CI budgets

| Check | Where | Limit | Why this number |
|---|---|---|---|
| Binary size, head vs base (headless release, same runner) | `bench.yml` job `size` (PRs) | fails above **+3%** | Size is deterministic for a fixed toolchain; typical PRs move it by under 1%. 3% of 19 MB is 0.6 MB: a new dependency has to be justified. |
| Binary size, absolute (every release target, GUI features) | `release-build.yml` step `Size budget` | fails above **47 MB** | Shipped set `gui,web,keychain,plugins,os-notify`. x86_64 Linux measured 44.30 MB locally, ~45.6 MB on CI runners est. (+3%, see the perf row), budget +3% on that. Other targets not measured yet: set from the first release log if one is over. |
| Binary size, absolute (default + GUI features) | `perf.yml` | fails above **44 MiB** | CI measured 45.29 MB (local 43.97 MB), so 1.9% headroom. |
| Key bench, head vs base | `bench.yml` job `criterion`, step `Key bench gate` | fails above **+40%** twice in a row | Same-runner base and head cancel machine speed; run-to-run noise of the quick profile is 6% median, up to 55% on small benches. 40% with one automatic re-run keeps flakes rare. Slow benches (frame, probe, feed, `list_sessions`, `append_event`, rules attention) only. |
| Per-op budgets | `budgets` job | see Budgets above | unchanged |
| Desktop probe: first frame, idle CPU, switches/s, RSS (empty, demo 2000; Stage only since PLAN 17) | `perf.yml` job `desktop-probe` (main, nightly, PRs labelled `perf` or touching `apps/` / `crates/neil-ui/`) | measured x 1.5; first frame 1000 / 2000 ms; floors for idle CPU and switches of near-zero runs | A 1.5x regression fails (PLAN 11.2). Numbers in [Desktop probe](#desktop-probe). |

`scripts/perf-baseline.sh` prints the same numbers locally (sizes, `--version` and
`sessions list` start time, idle RSS and threads of the host with an empty data dir and with
the demo fleet; `--bench` adds the quick criterion profile; `--gui` adds the GUI binary).
Measured on the container above with the chosen profile: `--version` 5.2 ms, `sessions list` 11.4 ms, idle RSS of the host with no sessions 17.4 MB on 4 threads (before: 4.5 ms, 10.3 ms, 23.1 MB, 5 threads; the first two are within noise).

## Regression reporting (CI)

`.github/workflows/bench.yml`:

- **budgets** (PR and main): runs the three budget benches; a failed budget fails the job.
- **criterion** on PRs: builds the base commit and the PR on the same runner, runs both with
  the quick profile, and runs `critcmp base pr --threshold 10`. Benches that changed by
  more than 10% (slower or faster) go in the job summary and in one sticky PR comment.
  The quick profile is noisy: re-run before trusting one outlier. The comment does not fail
  the job; budgets do.
- **criterion** on `main`: full profile, results exported (`critcmp --export`) as an
  artifact kept 90 days (PR artifacts 14 days), so a trend can be rebuilt by downloading
  the artifacts. Compare any two with `critcmp a.json b.json`.

## Baseline

Quick profile (`--warm-up-time 1 --measurement-time 2 --sample-size 20`), shared
cloud container, release build. Median estimate. Re-measure on your machine before
comparing.

| Bench | Time |
|---|---|
| board build 20 / 200 / 2000 | 9 µs / 115 µs / 1.45 ms |
| ui `fleet_rows_for` 20 / 200 / 2000 | 2.6 / 25 / 232 µs |
| ui `fleet_window_at` 2000 | 81 µs |
| ui frame (rows+window+annotate) 20 / 200 / 2000 | 7.6 / 36 / 322 µs |
| ui stage Triage frame view-model (line + pane) 2000, budget 2 ms | 53 µs |
| stage Triage renderer probe (`NEIL_LAYOUT=stage neil demo`, 2000 sessions: first frame, idle CPU, RSS) | 1160-1229 ms, 0.85-0.95 %, 239-242 MB (see [Desktop probe](#desktop-probe)) |
| stage over a running terminal (PLAN 13.6, `scripts/stage-probe.sh`, `NEIL_PERF=probe`; demo with `NEIL_DEMO_TICKER=1`, `NEIL_DEMO_ARRIVAL`; 1920x1080, Xvfb + llvmpipe, container, `ci-opt` build): PTY resizes added by an ask arriving / Ctrl+Shift+N / a visit opening / a send (`y`, Enter) / Esc, budget exactly 0 each (I14); a person's own act, Alt+Enter, added 1 | 0 / 0 / 0 / 0 / 0 (Alt+Enter: 1) |
| same probe, window render (`perf::frame_end`) with one / two / three panes while the terminal prints every 100 ms, p50 and worst per-second p95, budget p95 2 ms | 0.66 ms, 1.0 ms / 0.68 ms, 0.76 ms / 0.83 ms, 0.86 ms (the terminal text paints outside this render; about 1 render a second) |
| ui three panes at 1920, headless `blitz-dom` (`gui::views` test `three_panes_stay_under_the_node_budget`, budget 1,000) | 100 nodes |
| ui Sessions lens (`budgets`, 2000 sessions): `lens_rows` / `lens_rows` no fold / `title_key` x2000 / `lens_window` | 0.47 ms / 0.47 ms / 166 µs / 0.25 µs (budgets 1 ms / 1 ms / 200 µs / 300 µs) |
| ui lens frame view-model (2 columns + peek / with the loaded detail / 1 column + peek), budget 2 ms | 30 / 32 / 24 µs |
| ui strip (`budgets`, 2000 sessions, a queue of 1,197): `strip::sync` + the strip view-model at 1440 and 420 px + the menu band, budget 50 µs | 15 µs |
| lens renderer probe, headless `blitz-dom` (`gui::lens` tests, `ci-opt`): nodes at 2 columns x 40 lines, a peek of two inner columns with every block (budget 1,500) | 1,195 nodes; first build 2.6 ms, redraw after a key 0.4 ms (1 column: 1.3 ms / 0.2 ms) |
| ui top bar 2000 / `visible_ids` 2000 | 236 / 251 µs |
| ui `filter_board` 2000 / `fleet_html` full 2000 | 118 / 630 µs |
| palette `score` | 261 ns |
| palette search 2000: `""` / `refactor` / `s mod 3` | 0.57 / 0.90 / 2.5 ms |
| vt feed 64 KiB / 1 MiB / warm 4 KiB | 1.3 ms / 19.7 ms / 156 µs |
| vt `screen_text` / `render_html` (50x200) | 228 / 473 µs |
| vt `render_html` 120x400 | 2.7 ms |
| vt `history_lines` (2 MiB scrollback) / `scrollback_view(500)` | 14 ms / 2.0 ms |
| vt `probe` fixtures / busy 50x200 screen | 68-82 µs / 240 µs |
| rules state step per event / attention per session | 7.3 / 5.0 µs |
| rules attention for 2000 / queue 2000 / replay 1000 events | 10.7 / 9.9 / 23.9 ms |
| storage `append_event` / `list_sessions` (2000) | 46 µs / 2.2 ms |
| storage `events_since` / `recent_events(50)` | 63-67 µs / 2.8 ms |
| storage `unread_count` one / all 2000 | 17 µs / 33.6 ms |

## Rail with 500 sessions (search and groups)

`cargo bench -p neil-ui --bench ui -- rail500 --quick`, container, release profile.

| Step | Time |
|---|---|
| `rail_search::index` (once per board read, off the UI thread) | 104 µs |
| `rail_search::filter` per key press | about 0.51-0.52 ms |
| `fleet_rows_for` | 62 µs |
| `fleet_window_at` | 23 µs |

A key press in the rail filter scores prepared strings only, so it stays well under one frame.

## Hot spots found

- `unread_count` called per session is an N+1: 33 ms for a 2000-session board read. One
  `GROUP BY session_id` query would be about 1 ms. It is the biggest single cost in a
  full board refresh.
- `history_lines` copies the whole scrollback (14 ms at 2 MiB). Fine on demand (search,
  copy), not for a tick.
- `recent_events` filters by `kind` without an index (2.8 ms over 100k rows).
- Rules cost ~5-7 µs per CEL expression; replaying a long event log (24 µs/event) is the
  rule engine's linear cost. Keep replays off the frame path.
- The frame itself builds rows for the whole fleet and windows afterwards
  (`fleet_rows_for`, 232 µs at 2000): under budget, but it grows with the fleet.
- [Allocator study](design/alloc-study.md): system allocator kept; container numbers, local repro script.

## Desktop probe

`scripts/perf-probe.sh` on the release window (`cargo build --release -p neil-desktop
--features gui`), Xvfb + llvmpipe, `IDLE_SECS=20 RUNS=3` as in `perf.yml`; the range of two
medians of 3 runs, Linux container, 4 cores. Re-baselined for PLAN 17.4 (Stage the only
layout) on 2026-12-09 in a second container; the earlier rows are kept below for reference. First frame is process start to
the first frame that shows the first board read (`neil-perf first-frame`). Budgets
(`perf.yml`) are these x 1.5 (PLAN 11.2), except the agreed first-frame budgets and the
floors where 1.5x of a near-zero number is under shared-runner noise.

| Run | First frame | Idle CPU | Switches/s | RSS | Budgets (frame / CPU / switches / RSS) |
|---|---|---|---|---|---|
| **PLAN 17.4:** empty data dir (Stage) | 759-848 ms | 0.45-0.50 % | 9.0-9.2 | 214 MB | 1000 ms / 0.75 % / 14 / 321 MB |
| **PLAN 17.4:** demo, 2000 sessions (Stage) | 1398-1595 ms | 1.15-1.20 % | 22.6-26.6 | 256-258 MB | 2000 ms / 1.8 % / 40 / 387 MB |
| same container, base before the removal: demo 2000, Stage | 1394-1440 ms | 1.25 % | 22.9-23.2 | 256 MB | — |
| earlier: empty data dir (classic) | 597-598 ms | 0.00 % | 1.4 | 197 MB | 1000 ms / 0.5 % floor / 5 floor / 300 MB |
| earlier: demo, 2000 sessions, classic | 1156-1236 ms | 0.25-0.30 % | 14.9-15.1 | 222-224 MB | 2000 ms / 0.5 % floor / 23 / 340 MB |
| earlier: demo, 2000 sessions, Stage (`NEIL_LAYOUT=stage`) | 1160-1229 ms | 0.85-0.95 % | 23.1 | 239-242 MB | 2000 ms / 1.5 % / 35 / 360 MB |

The window's very first render (`neil-perf first-paint`, before any board read) came at
about 550-960 ms in the same runs (demo: 900-960 ms; the read follows 40-200 ms later).
Release binary: 47,758,600 B then; 47,922,568 B after the classic removal (rustc 1.100.1; 48,968,072 B before it on the same toolchain). GitHub runners have not been measured with these budgets yet:
if the first CI runs sit near a budget, re-measure there and set x 1.5 of the runner.


## Terminal UI frame (`cargo bench -p neil-tui --bench frame`)

TUI plan 0.12 / 0.13. Shell at 200x60 on demo data; one key (`j`/`k`) per iteration.
Release profile; `neil-tui`, `cascivo-tui`, `ratatui-core` and `ratatui-crossterm` at
opt-level 3 (hot path, as `neil-vt`); binary cost of that: +52 KB.

| Bench | Median | Budget (`bench.yml`) |
|---|---|---|
| `tui/key_to_buffer_10k` | 278 us | 1.0 ms |
| `tui/key_to_buffer_100k` | 278 us | 1.5 ms |
| `tui/key_to_bytes_10k` (ratatui diff + crossterm encoding) | 436 us | 1.5 ms |
| `tui/view_build` (2000 sessions) | 0.76 us | 0.2 ms |

The PTY numbers (`scripts/tui-probe.sh`) are in [PERFORMANCE.md](PERFORMANCE.md#terminal-ui-budgets-tui-plan-012--013).
