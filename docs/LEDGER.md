# Ledger

The Ledger view (fourth tab; `ctrl+4` or **Go to Ledger** in the palette) and `neil ledger` show how many
tokens your agent sessions use, and an optional USD estimate.

## Sources

| Source | What is read |
|---|---|
| Local Claude transcripts, `<CLAUDE_CONFIG_DIR or ~/.claude>/projects/<cwd>/<session id>.jsonl` | Token counters, model, timestamp and sidechain flag of each assistant message. **Never the text.** |
| Sub-agent files `<session id>/subagents/agent-*.jsonl` | The same, counted as sub-agents of the session |
| Subscription runs | The cost Claude reported (`✓`), and tokens when it gave them |
| Cloud and opencode sessions | Nothing. They are listed last as `unknown`, never as zero |

A teleported session whose transcript is only partly local shows `≥` in front of its tokens.
Neil reads transcripts in the background: at start, every 60 s for running local sessions, and
when a session ends. A file is read again only when its size or time changed.

## The USD estimate

`Σ tokens × price(model)`, labelled `~` and "API-equivalent estimate, prices as of <date>".
It is notional on a flat-rate plan. It does **not** model fast mode, service tiers, server tool
fees or batch discounts. A model without a price keeps its tokens and shows `unknown`.
Costs that Claude reported (`✓`) are summed separately and never mixed into the estimate.
The Ledger also draws tokens per hour (last 7 days) and cost per day as charts (`docs/CHARTS.md`).
Press `$` to hide or show every USD figure; tokens always stay.

## Keys (Ledger view)

`,` `.` earlier / later period · `<` `>` shorter / longer period (day, week, month, all) ·
`v` list mode (days, sessions, models, profiles, repos) · `$` USD · `enter` open the session.

## Config

```toml
[ledger]
show_usd = true          # start value of the $ toggle
daily_warn_usd = 20.0    # unset = no warning
[ledger.prices."claude-opus-5-5"]   # USD per million tokens; longest prefix wins
input = 4.0
output = 20.0
cache_read = 0.2
cache_write_5m = 5.0
cache_write_1h = 8.0
```

`daily_warn_usd`: once today's estimate plus reported cost passes it, one `budget_warn`
notification is sent per local day. The text holds numbers only. It is off unless you set it.

## CLI

`neil ledger [--period day|week|month|all] [--by day|model|session|repo|profile] [--json]`

`--json` keeps `usd.estimate` and `usd_actual` apart; `--by session` includes a `sub_agents`
block per session.

## Plan limits

The Ledger title shows the tightest limits (`5h 62% · 14:20`), the detail pane lists every
window, and `neil usage [--json]` prints the same. A fresh limit that is red adds one warning
line at the top of the list.

* **What you see.** One line per profile and window: `5h`, `7d`, `7d opus`, `7d sonnet`. On an
  enterprise login there are no windows, so one `spend` line shows the percent and
  `$42.50 of $100.00`. Each line has the reset as a clock time and a countdown.
* **Colours.** Quiet below 75 %, amber from 75 %, red from 90 % or when the CLI says
  `rejected`, grey when the data is older than 15 minutes (the footer says "as of 3 min ago").
* **No data.** The pill reads `usage: unknown` with one line on how to get it. It is never `0 %`.
* **Estimates.** The numbers above are the server's. A forecast ("at this rate the 5h limit is
  reached at 13:05, 50 min before the reset") is our estimate, starts with the word `estimate`,
  and is left out when there is too little data. It needs hourly token history (`usage_hour`).
* **Notifications.** When a line crosses 75 % (warn), reaches 100 % or `rejected` (hit), or
  opens again after a hit (reset). They use the kinds `limit_warn`, `limit_hit` and `limit_reset`, so the `[notify.kinds]`
  switches for those kinds apply. Old data never notifies. A notification that was not shown is tried again.
* **Queue hook.** `limits_cmd::queue_gate(db, cfg, profile, now)` answers `Go` or
  `Wait { until, why }`. It blocks only on a fresh limit that is reached (100 % or rejected),
  never on a warning. It reads the database only. The orchestrator asks it before queued work
  starts (`Orchestrator::set_queue_gate`); on `Wait` the session stays queued and is looked at
  again on the next pass. Nothing sleeps.
* **Where the data comes from.** The cloud host stores the last `get_usage` answer
  (`limits_snapshot`, source `get_usage`) and `rate_limit_event` rows (`limits`, source
  `rate_limit_event`). The status line fallback writes `limits` rows with another source. This
  code only reads them; a 20 s poller recomputes the view and never spawns a process.

### Usage in the lanes

The lanes show the same limits without opening the Ledger.

* **Strip.** On the right of the footer, hidden under 60 columns. Wide: `5h 62% ▲ limit 13:05 · 7d 31%`.
  Narrow: `5h 62%▲ →15:00`. `▲` means the forecast reaches the limit before the reset, `!` means 90 % or more.
  Old data ends in the word `old` (grey). No data reads `usage: unknown`, never `0 %`.
* **`%` card.** `%` opens a usage card in Details (and `%` or `Esc` closes it): each window with percent,
  reset, the estimate, the burn of this hour, and the five local sessions that used most this hour.
  Cloud sessions have no local usage and are not listed. `neil usage --json` has the same list as
  `top_burners`, and each line has `forecast_after`.
* **Start preflight.** The start forms (`a l`, `a c`, `a q`) show one line: `after start: 5h limit
  about 12:40 (now 13:05)`. It is the estimate if one more typical session (the mean of this
  hour's top burners) started now. It shows only when the history is thick enough (three hours of use in the
  window) and the limit would be reached before the reset. Otherwise there is no line.
* **Forecast hold.** With `[limits] hold_queue_on_forecast = true` (default) the queue also waits when a
  reliable forecast says the limit is reached before the reset. The row reads `queued: limit forecast` and starts
  by itself when the forecast clears. This hold applies only to starts nobody typed (a workflow step,
  a schedule); a start by hand is never held by a forecast. A thin history never holds. A reached limit
  still holds every start, as before.
* **One reader.** The lanes read the hub's Ledger data on a job at most every 20 s, and only when the
  snapshot loads. There is no timer, thread or process of its own; the 20 s poller stays the only reader.
