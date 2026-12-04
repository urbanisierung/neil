# Benchmarks

Criterion benches for the hot paths, per-op budgets that fail when exceeded, and a CI job
that diffs every PR against its base.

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
| `probe` of one 50x200 session (per tick) | 3 ms | ~0.23 ms |
| `screen_text` / `render_html` / warm `feed` of 4 KiB, 50x200 | 2 / 10 / 3 ms | ~0.2 / 0.5 / 0.2 ms |
| `list_sessions`, 2000 sessions | 25 ms | ~1.7 ms |
| `events_since` one session / `unread_count` one session | 2 / 1 ms | ~0.03 / 0.012 ms |
| `unread_count` for all 2000 sessions (board read) | 150 ms | ~33 ms |
| `append_event` | 2 ms | ~0.012 ms |
| Plugin `dispatch`, no subscriber / one subscriber (caller side) | 2 / 20 µs | ~17 / 60 ns |
| Plugin `on-event` end to end per event (queue hop + wasm call) | 200 µs | ~0.6 µs |
| Start with a cached `.cwasm` (1 plugin) | 250 ms | ~1.5 ms |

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
