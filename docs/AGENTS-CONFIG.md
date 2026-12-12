# Configuring Neil as an agent

This guide is for an AI agent (Claude Code or another) that edits Neil's configuration:
settings, `[[source]]` feeds, `[[subscription]]` watches, profiles and workflow files. It
gives you an exact spec and a check loop, so you never guess a key or a value.

The same text is in the command palette: **Copy agent config guide**. A ready skill is in
[skills/neil-config/SKILL.md](skills/neil-config/SKILL.md).

## Safety rules

1. **No secrets in any file.** Never write a token, password or API key into a config or
   workflow file. Neil refuses to load a file with keys such as `token`, `secret`,
   `password` or `api_key`. Ask the user to store the value with `neil secret set <name>`
   (it reads one line from stdin into the OS keychain). A workflow refers to it by name:
   `env = { GH_TOKEN = { secret = "gh_token" } }`. You never read or print the value.
2. **Edit only the user's own files.** These are the user config (`neil config path` shows
   it) and the files in `<config dir>/workflows/`. Do not edit `/etc/neil/neil.toml`. Do
   not edit a repository's `./neil.toml` or `.neil/workflows/`: they are shared with other
   contributors, and Neil does not load repository workflows.
3. **Check before you replace.** Write a candidate file first. Check it with
   `neil config check --file <candidate> --json`. Replace the real file only when `ok` is
   `true`. `neil config set|unset|add|rm|rename` do this check for you.
4. **Keep the user's comments and order.** Change only the keys you must change.

## The spec

The spec is generated from the code, so it is always current.

| Command | Gives |
|---|---|
| `neil config schema --format json-schema` | JSON Schema (draft 2020-12) of `neil.toml`. Workflow files are `$defs/Workflow`. The same text is in [neil.schema.json](neil.schema.json). |
| `neil config explain <key>` | Docs, default, current value, type, allowed values, keys, required keys and an example in TOML |
| `neil config explain` | Every documented key with its default |
| `neil config path` | The config layers and the file `neil init` writes |

Key paths are dotted. An array of tables adds no segment (`subscription.kind`). A map key
is any name (`profiles.work.label`). A `workflow.` prefix addresses a workflow file
(`workflow.step`, `workflow.schedule.cron`). Examples:

```sh
neil config explain subscription          # keys, required keys, two full examples
neil config explain subscription.events   # allowed values
neil config explain source.kind
neil config explain workflow.step         # one line per step kind with its keys
neil config explain workflow.step.kind
```

## The edit loop

1. Read the spec for the keys you change (`neil config explain <key>`).
2. Copy the user config to a candidate file and edit the candidate.
3. Run `neil config check --file candidate.toml --json`. The candidate takes the place of
   the user config. The other layers still apply, so references to them resolve. Nothing
   is written.
4. If `ok` is `false`, fix each error. Use its `path` and `hint`, and run
   `neil config explain <path>` when the hint names it. Go back to step 3.
   If `neil config check` still fails after two attempts, stop. Tell the person to start a
   new session with `neil config agent --model sonnet`. Do not retry in a loop.
5. When `ok` is `true`, copy the candidate over the user config. Then run
   `neil config check --json` on the real layers.

For a workflow file, run the same check on the workflow file. Neil sees that the file is a
workflow (it has `[[step]]`). Neil checks it with the built-in step kinds and the profiles
of the current config. Then put the file in `<config dir>/workflows/<name>.toml`.

The report of `--json` (exit code 0 when `ok`, else 2):

```json
{
  "ok": false,
  "kind": "config",
  "files": ["/home/me/.config/neil/candidate.toml"],
  "errors": [
    {
      "file": "/home/me/.config/neil/candidate.toml",
      "line": 8,
      "col": 1,
      "path": "subscription[acme-ci].kind",
      "message": "unknown \"gitlab\"; use github or claude",
      "hint": "Use one of: github, claude. See: neil config explain subscription.kind"
    }
  ],
  "warnings": []
}
```

`line` and `col` are `null` when the problem has no single place (for example, a missing
key). A parse error stops the check of that file at the first problem. After you fix it,
run the check again to see the next one.

## Worked example: a subscription

Goal: tell the user when CI fails or a review is requested on `acme/api`.

```sh
neil config explain subscription          # required: id | kind
neil config explain subscription.events   # allowed values
```

Add this to the candidate:

```toml
[[subscription]]
id = "acme-ci"
kind = "github"
repos = ["acme/api"]
events = ["ci_failed", "review_requested"]
ignore_authors = ["dependabot[bot]"]
every_secs = 120
notify = true
```

```sh
neil config check --file candidate.toml --json    # until "ok": true
cp candidate.toml ~/.config/neil/neil.toml         # the "write target" of: neil config path
neil sub ls                                        # the subscription is listed
neil sub check acme-ci                             # one poll now
```

A `claude` subscription reads a Claude connector (MCP server) instead. Its required keys
are `connector` and `target`. It costs money, so keep `max_budget_usd` and
`max_runs_per_day` low:

```toml
[[subscription]]
id = "deploys-channel"
kind = "claude"
connector = "slack"
target = "#deploys"
every_secs = 900
max_budget_usd = 0.05
max_runs_per_day = 24
```

The adding command does the same in one step, with the check included:

```sh
neil config add subscription --id acme-ci kind=github 'repos=["acme/api"]' 'events=["ci_failed"]'
```

## Worked example: a workflow

Goal: each weekday at 08:00, ask Claude to sum up the open pull requests of `acme/api`,
then show a notification.

```sh
neil config explain workflow              # keys of a workflow file and a full example
neil config explain workflow.step         # step kinds and their keys
neil config explain workflow.schedule     # cron, timezone, profile, ...
```

`<config dir>/workflows/morning-prs.toml`:

```toml
name = "morning-prs"
description = "Sum up the open pull requests of acme/api"

[schedule]
cron = "0 8 * * 1-5"
timezone = "Europe/Berlin"
profile = "work"            # must be a profile of the config
missed = "run-once"

[defaults]
timeout = "30m"

[[step]]
id = "sum"
kind = "claude"
repo = "acme/api"
prompt = "List the open pull requests of acme/api and what each one waits for."

[[step]]
id = "tell"
kind = "notify"
if = "steps.sum.outputs.status == 'done'"
title = "morning-prs"
text = "Summary ready in session ${{ steps.sum.outputs.session_id }}"
```

```sh
neil config check --file morning-prs.toml --json   # "kind": "workflow"
neil wf show morning-prs                           # after you copy it into the workflows dir
neil wf run morning-prs --dry-run                  # what each step would do; runs nothing
```

A step that needs a credential refers to a keychain secret by name and never by value:

```toml
[[step]]
id = "release-notes"
kind = "run"
argv = ["gh", "release", "view", "--json", "body"]
env = { GH_TOKEN = { secret = "gh_token" } }   # the user runs: neil secret set gh_token
json = true
```

## For Claude Code

Put this in a `CLAUDE.md` (yours, not one in a shared repository) or use the skill in
[skills/neil-config/SKILL.md](skills/neil-config/SKILL.md):

```markdown
## Neil config
- Before you edit Neil's config or workflows, read docs/AGENTS-CONFIG.md (or run
  `neil config explain <key>`). Never guess a key or a value.
- Edit a candidate copy. Loop `neil config check --file <candidate> --json` until
  `"ok": true`, then replace the user config. Workflows: `<config dir>/workflows/`.
- Never write a secret into a file. The user stores it with `neil secret set <name>`.
```

## Started by Neil

`neil config agent [REQUEST…]` and the palette item "Configure with agent" start a local session in the user config directory with this guide as the first message. The prompt names the absolute path of the `neil` binary: use it when `neil` is not on `PATH`. The permission mode is the profile's, so the person approves edits and other commands as usual. Only `<neil binary> config …` is pre-allowed for this one session (`--allowedTools "Bash(<neil binary> config:*)"`), so call neil by exactly that path and no other way.

Neil starts this session with `--model <m>`: `config_agent.model` (default `haiku`), or the one-off `neil config agent --model <m>`. The model is in the session title. A resume after a Neil restart repeats the model and the allowed rule. Only this session gets the flag; opencode ignores it. If `neil config check` fails twice, tell the person to re-run with `--model sonnet`. Neil never switches the model for you.
