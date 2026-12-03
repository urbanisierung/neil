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
