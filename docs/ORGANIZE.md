# Session names

Neil can give each session a short name. A cheap Claude model writes it. This is off by default.

## Turn it on

```toml
[organize]
naming = true        # default false
model = "haiku"      # default haiku
budget_usd = 0.01    # most one name may cost
max_per_day = 100    # most names per day
```

Only your user config sets this section. A repository file cannot.

## What happens

- Neil starts one local `claude -p` run with no tools and one turn.
- The run happens when a session starts, shows its first output, or ends.
- One run at a time. One session runs at most once in 30 seconds.
- If the input did not change, Neil does not call the model again.

## Commands

- `neil name <session-id>` names one session now. `--dry-run` shows the prompt and sends nothing.
- `neil rename <session-id> <title>` sets a manual name.

## Manual name wins

A name you set with `neil rename` is never replaced by an AI name. The AI name only
replaces an older AI name.

## Privacy and cost

- Neil knows no prompt text. The model gets the title, repository, folder, branch and pull request titles.
- Neil hides secrets in that text first, then cuts it to 1500 characters.
- The text is marked as untrusted data. The model must answer one JSON object. Neil checks it.
- Neil never reads your tokens or keys. The run uses your own `claude` login.
- Cost shows in the Ledger as `namer`. A run counts against `max_per_day` before it starts.
