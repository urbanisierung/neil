# Session names and groups

Neil can give each session a short name. A cheap Claude model writes it. This is off by default.

Neil can also suggest groups for your sessions. See [Group suggestions](#group-suggestions).

## Turn it on

```toml
[organize]
naming = true        # default false
model = "haiku"      # default haiku
budget_usd = 0.01    # most one name may cost
max_per_day = 100    # most cheap-model runs per day (naming and grouping share it)
suggest = false      # default false; the model also suggests groups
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

- Neil stores a short snippet (200 characters at most) of each session's first prompt. It hides secrets, e-mail addresses and URL credentials first. The model gets the title, repository, folder, branch, pull request titles and this snippet.
- Neil hides secrets in that text first, then cuts it to 1500 characters.
- The text is marked as untrusted data. The model must answer one JSON object. Neil checks it.
- Neil never reads your tokens or keys. The run uses your own `claude` login.
- Cost shows in the Ledger as `namer`. A run counts against `max_per_day` before it starts. Naming and grouping runs share this one daily cap.

## Group suggestions

Neil looks at the sessions that are in no group and proposes groups. It never groups
anything by itself: you accept, accept all, or dismiss.

**Free suggestions** use no model and cost nothing:

- Two or more ungrouped sessions in the same repository, on the same branch, or on the same
  pull request become a new group.
- An ungrouped session that has the repository or branch of most sessions in a group is
  offered a move into that group.

**Model suggestions** are off by default. Set `organize.suggest = true`. Then one `claude -p`
run reads a list of up to 60 ungrouped sessions (name, repository, branch) and the group
titles. It answers strict JSON. Neil rejects the whole answer if it has an unknown session,
an unknown group, a session in two suggestions, or a title over 80 characters. If the
sessions did not change, Neil does not ask again.

### Accept with one key

Open the menu (`Ctrl+P`) and run **Organize sessions**.

- `Enter` accepts the suggestion under the cursor.
- `a` accepts all.
- `d` dismisses the suggestion. Neil does not show it again.
- `r` asks the model again (only when `organize.suggest` is on).
- `Esc` closes.

A new group is made as an automatic group. Sessions in a group you made are never moved
out of it. If you rename or change a group Neil made, Neil stops adding sessions to it.

### Commands

- `neil organize` prints the suggestions. It runs the model layer when `organize.suggest`
  is on and keeps the answer for the Organize dialog. It does not change any group.
- `neil organize --dry-run` prints the free suggestions and the model prompt. It runs and
  writes nothing.
- `neil organize --apply` accepts every suggestion shown.
- `--json` prints the suggestions as JSON.

### Privacy and cost

- The model sees the same kind of facts as for names: name, repository, branch and the
  redacted first-prompt snippet (cut to 100 characters here). Neil hides secrets first and cuts the text to 12000 characters.
- Cost shows in the Ledger as `organizer`. A run counts against `max_per_day` before it
  starts. The cap is shared with naming runs. The Organize dialog shows how many runs are left today.
- Dismissed suggestions and the model answer are stored in Neil's local database only.
