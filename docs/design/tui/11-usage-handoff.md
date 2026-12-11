# 11 Handoff: lane `tui9-usage`

Spec: [`11-strategy-r2.md`](11-strategy-r2.md) S1, plan [`11-strategy-r3-plan.md`](11-strategy-r3-plan.md)
§2.1. Branch `stage/tui9-usage`. Demo data only.

## What shipped

| Piece | Where |
|---|---|
| `forecast_after(window, history, extra, now)`, `top_burners(rows, n)`, `reliable(window, history, now)` (pure, unit tests first) | `neil-core/src/limits.rs` |
| `strip_text(view, offset, width)` (wide, narrow, unknown, stale), `LimitLine.{reach_at, burn, reach_after, reliable}`, `LimitsView.burners` | `neil-ui/src/views/ledger/limits.rs` |
| Strip in the lanes footer (hidden under 60 columns), `%` card in Details, preflight line, `queued: limit forecast` words | `neil-tui/src/views/lanes/usage.rs` (new) |
| Queued glyph `◷` (never `!`) | `neil-tui/src/views/status.rs` (appended) |
| Forecast gate: `forecast_gate`, `queue_gate` reads `limits.hold_queue_on_forecast`; `neil usage --json` gains `forecast_after` and `top_burners` | `apps/neil-desktop/src/limits_cmd.rs` |
| Queue: `WHY_FORECAST`, soft hold that applies to unattended starts only | `neil-orchestrator/src/queue.rs` |
| Config `[limits] hold_queue_on_forecast` (default true, user layer), settings row, capability `data.limits` | `neil-core/src/config/{schema,docs}.rs`, `capabilities.rs`, `lens/settings.rs`, `settings/form.rs` |
| Docs | `docs/LEDGER.md` ("Usage in the lanes"), `LANES.md`, `CONFIG.md`, `CAPABILITIES.md`, `CHANGELOG.md` |

Tests: `neil-tui/tests/lanes_usage.rs` (snapshots at 80x24, 120x40, 200x60 for normal, rising `▲`, `!` at 92 %,
unknown, stale `old`; `NO_COLOR` for rising and hot; the card; the preflight line), unit tests in `usage.rs`,
`limits.rs` (core and ui), `limits_cmd.rs`, and `neil-orchestrator/tests/queue.rs`.

## Decisions taken inside the lane

- **A start by hand is never held by the forecast.** Every spawn goes through the queue, so the gate cannot
  tell a start by hand from a workflow step. `SpawnRequest` got `unattended: bool` (default false); the workflow
  runner sets it. A gate answer with `why == WHY_FORECAST` is a *soft* hold that only affects unattended starts;
  every other `Wait` (limit reached) is *hard* and holds every start, as before. One shared touch in
  `orchestrator.rs` (`blocked_profiles` returns `(hard, soft)`; `start_ready` uses `pop_startable`) and one in
  `apps/neil-desktop/src/workflows.rs` (`unattended: true`). Subscription and schedule starts that spawn through
  other paths are not marked yet (see Deferred).
- **"One more session"** for the preflight and `forecast_after` is the mean of this hour's top burners. No burners:
  no preflight line.
- **Reliable** = three hours with some use inside the window, a reset time known, and the data fresh (15 minutes).
  Only a reliable forecast holds the queue or shows the preflight line. A thin history shows a forecast text
  (as before) but never holds.
- **Data path.** The lanes ask the hub's Ledger loader (`HubHooks::load(ViewId::Ledger)`) on a blocking job when the
  snapshot loads, at most every 20 s. There is no new hook, timer, thread or process; `usage.rs` is read by a test
  that fails if it names one. The app's own 20 s poller stays the only reader of the database. (Cost: a Ledger
  load per 20 s while lanes are open; see Kit gaps and Deferred.)
- Top burners are for the current clock hour (`usage_hour_session`), the same hour the forecast's burn uses.

## Cut or deferred

- A light `limits` hook on `HubHooks` (so the lanes need not load the whole Ledger view for the strip). Deferred:
  it adds a field every test's `HubHooks` literal has to set.
- Marking subscription and `neil schedule` starts as `unattended` (only the workflow runner does it now), so they
  are not yet held by the forecast.
- The `queued: limit forecast` text is derived in the TUI from the same data the gate used
  (`held_why`); the gate's own `why` is not stored for the UI (`queue.hold.<profile>` keeps only `until`).
- The strip shows the active profile's windows only (the usage pill's rule). No per-profile switcher.
- Palette entry for `%` (the key and the footer hints are there).

## Shared touch points changed

- `views/lanes/mod.rs`: `pub mod usage`, state field `usage`, two `Msg` variants (`UsageCard`, `UsageRead`),
  the `%` arm and the `Esc` arm of `key()`.
- `views/lanes/{status,view,local,picker}.rs`: one call each (refresh, card dispatch and footer strip, preflight).
- `views/status.rs`: `queued()` badge, appended.
- `neil-ui/src/stage/keys.rs`: `("%", "usage")` in `PROJECTS`, `ACTIVITIES`, `DETAILS`; `golden/howto.txt`.
- Config: `neil-core/src/config/{schema,docs}.rs`, `docs/neil.schema.json`, the `CONFIG.md` block, a `Plan limits`
  def in `lens/settings.rs` and a group in `settings/form.rs` (the schema test needs both), capability `data.limits`.
- `neil-orchestrator`: `SpawnRequest.unattended`, `SpawnQueue` soft holds (`queue.rs` is the lane's file;
  `orchestrator.rs` got the two call sites above).

## Gates

See the end of this file for the outputs of `scripts/tui-probe.sh` and `scripts/size-gate.sh`.

## Kit gaps (generic)

- A status line that takes several right-aligned segments with priorities would replace the hand-computed
  widths of the footer row (keys, usage strip, shell keys).
- A text node that keeps leading spaces when it wraps (indented muted lines lose their indent).

## Gate outputs (release, `tui,web,keychain,plugins,os-notify`, Linux x86_64)

`scripts/size-gate.sh target/release/neil 20971520`

```
base  (docs commit d1a7fab): 21,795,056 bytes  (already over the 20,971,520 gate; CI step is report-only)
lane  (this branch)        : 21,844,336 bytes
delta                      : +49,280 bytes
```

The gate was not raised and no size work was started (H10').

`scripts/tui-probe.sh <binary> demo` (200x60), two runs each, alternating, on a quiet machine:

```
                 base            lane
first frame      55.5 / 53.4 ms  66.2 / 51.1 ms   (budget 1500)
key p99           1.41 / 1.38 ms  1.40 / 1.56 ms  (budget 1.5)
pty p99           within budget in every run
bytes/frame, idle CPU, ctx, RSS   within budget in every run
```

Key p99 sits at the 1.5 ms edge for the base commit as well (1.38 to 1.41 ms); one lane run read 1.56 ms.
A first lane run while another release build was loading the machine read 4.58 ms; that run is noise
from the build, not a result. The strip adds one `strip_text` call per drawn footer (a handful of
string formats; no I/O).
