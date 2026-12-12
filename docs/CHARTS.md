# Charts

Small built-in charts (line, bar, area) drawn as inline SVG at the top of three views, and
together in the **Charts** overlay (palette: Charts). Hover a chart for exact values.

| View | Chart | Source |
|---|---|---|
| PRs | PRs per day (opened, merged), CI pass rate (%), time to merge (h) | `pr.seen`, `pr.merged`, `pr.checks_passed`, `pr.checks_failed` events, last 30 days (UTC days) |
| Ledger | Tokens per hour (last 7 days), cost per day ($) | hourly usage rows; cost from the ledger rows (reported cost, else the price estimate) |
| Feed | Events per hour (last 48 h), plus one line chart per plugin metric | the Feed's events; `<plugin>.metric` events |

## Plugin metrics: the `<plugin>.metric` event contract

A plugin (API v2) with capabilities `poll` and `emit-events` declares
`[[emits]] kind = "<plugin>.metric"` and emits, from `poll`, JSON like

```json
{"chart": "log levels", "series": "errors", "value": 12, "unit": "logs", "ts": 1760000000}
```

- `chart`, `series` (non-empty text) and `value` (finite number) are required; a point without
  them is skipped. `unit` and `ts` (unix seconds; default: the event time) are optional.
- One line chart per (plugin, `chart`), titled `<chart> (<plugin>)`, one line per `series`.
- The subscription poller stores the events (adding `plugin` and `sub`). They are not shown as
  Feed rows; the chart reads the newest 5000 of them. The first poll of a subscription only
  primes the cursor.
- Example: `examples/plugins/tsuga-metrics/`.

## Performance

Charts are built by the view loaders on a blocking thread, never on the UI thread. Each series
is downsampled to at most 2048 points (min and max per bucket, so spikes survive). The GUI caches
the layout per chart version, size and theme, so a redraw without new data does no work.
