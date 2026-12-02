# Workflows

A workflow is a defined, repeatable task that neil runs for you: a TOML file with
inputs, triggers and an ordered list of steps. Examples ship in
[`examples/workflows/`](../examples/workflows).

```sh
neil wf list                         # every workflow neil can see, with its trust state
neil wf show fix-ci                  # parsed definition + validation errors
neil wf run fix-ci --input pr=acme/api#42 --dry-run
neil wf run fix-ci --input pr=acme/api#42
neil wf history [fix-ci]             # last runs (sqlite)
neil wf log <run-id> [--follow]      # live / past log of one run
neil wf trust ./.neil/workflows/x.toml   # pin a repository workflow (sha256)
neil wf serve                        # cron + event triggers in the foreground
```

In the GUI the command palette lists **Run workflow: \<name\>** for every runnable
workflow that needs no inputs; the run log streams into the *Workflow log* overlay
(palette: **Workflow log**).

## Where workflows live

| Location | Trust |
|---|---|
| `~/.neil/workflows/*.toml` | yours: trusted |
| `<repo>/.neil/workflows/*.toml` | **untrusted** until `neil wf trust <file>`; the trust is the file's sha256, so any edit makes it untrusted again |

An untrusted workflow can be listed, shown and dry-run; it never runs (fail closed).
A user workflow wins over a repository workflow with the same name.

## File format

```toml
name = "fix-ci"                       # [a-z0-9-], unique
description = "Ask Claude to fix the failing checks on a pull request"

[inputs.pr]
description = "owner/repo#number"
required = true

[[trigger]]                           # none = manual only
kind = "event"                        # manual | cron | event
event = "pr.checks_failed"            # neil event kind
if = "event.repo == 'acme/api'"       # CEL over {event}
inputs = { pr = "${{ event.pr }}" }

[defaults]
timeout = "30m"                       # per step unless the step sets one

[[step]]
id = "fix"
kind = "claude"
repo = "${{ inputs.repo }}"
prompt = "CI fails on ${{ inputs.pr }}. Fix it and push."
timeout = "1h"

[[step]]
id = "tell"
kind = "notify"
if = "steps.fix.outputs.status == 'done'"     # CEL; skipped when false
title = "fix-ci"
text = "Session ${{ steps.fix.outputs.session_id }} finished"
```

### Templates and conditions

* `${{ path }}` inserts a value: `inputs.<name>`, `steps.<id>.outputs.<key>`,
  `event.<key>`, `run.id`, `workflow.name`. Paths only — no expressions, no
  environment, no secrets. An unknown path is a validation error (before the run).
* `if` (any step), `until` (`wait`), `when` (`answer`) and trigger `if` are CEL,
  compiled by the existing rules engine (`neil_rules::Expr`). Variables:
  `inputs`, `steps` (`steps.<id>.status`, `steps.<id>.outputs`), `event`.

### Common step fields

`id` (required, unique), `kind`, `if`, `timeout` (`90s`, `10m`, `2h`),
`retries` (default 0), `backoff` (default `10s`), `continue_on_error` (default false).

### Step kinds

| kind | does | outputs |
|---|---|---|
| `claude` | starts a Claude Code session (`prompt`, `repo`, `env`, `title`, `profile`) and waits until it ends | `session_id`, `status`, `exit_code` |
| `run` | runs a program by argv — **no shell is ever added** | `exit_code`, `stdout`, `stderr` (redacted, last 64 KiB), `json` when `json = true` |
| `wait` | `for = "5m"`, or polls `until` (CEL) every `every` (default `30s`) until `timeout`; with `pr = "o/r#n"` the poll also reads the pull request (`pr.state`, `pr.checks`) | `waited_secs` |
| `answer` | answers the pending prompt of a session this run started (`session`, `answer` = `y`/`n`/`enter`/`1`–`9`, optional `when` CEL over `question`); same guard as the UI | `answered` |
| `notify` | desktop notification (`title`, `text`), redacted | — |
| `gh` | `action` = `view` / `checks` (read) or `comment` / `auto_merge` (write) on `pr = "o/r#n"`; only the existing compiled shapes; writes go through the CAS verifier | `json` (reads), `outcome` (writes) |

#### `run` on Linux, macOS and Windows

```toml
[[step]]
id = "update"
kind = "run"
argv = ["cargo", "update"]                   # same on every OS
cwd = "${{ inputs.dir }}"
env = { RUST_LOG = "info", GH_TOKEN = { secret = "gh_token" } }

[[step]]
id = "script"
kind = "run"
argv_unix = ["sh", "-c", "ls | wc -l"]       # explicit shell, per OS
argv_windows = ["pwsh", "-NoProfile", "-Command", "(Get-ChildItem).Count"]
```

`argv` is used unless an OS-specific `argv_linux` / `argv_macos` / `argv_unix` /
`argv_windows` matches (most specific first). A step without a matching argv fails
validation on that OS. Each argv element is templated on its own, so a value can
never split into more arguments. Templating into the script argument of a shell
(`sh`, `bash`, `zsh`, `fish`, `cmd`, `pwsh`, `powershell` followed by `-c` /
`/c` / `-Command`) is refused: pass the value through `env` instead. For portable
scripts prefer a program on every OS (`cargo`, `npm`, `python`, `just`, …) over shell.

## Triggers

| kind | fires |
|---|---|
| `manual` | palette / `neil wf run` (always allowed) |
| `cron` | `cron = "m h dom mon dow"` (5 fields, `*`, `a-b`, `*/n`, lists; local time) while `neil wf serve` or the GUI runs |
| `event` | a neil event of `event` kind, e.g. `session.exited`, `pr.checks_failed`, `pr.commented`, `pr.changes_requested`; `if` CEL filters; `inputs` maps event fields |

A workflow runs at most once at a time; a trigger that fires while it runs is
skipped and logged. An event fires a workflow at most once (dedupe on event id).

## Safety

* **Trust**: repository workflows need `neil wf trust` (sha256 pin) before any step runs.
* **`run` is the only arbitrary command execution in neil**, and only from trusted
  files. No implicit shell, no templating into shell scripts, child killed on timeout.
* **Secrets**: `{ secret = "name" }` reads the OS keychain (or `NEIL_SECRET_<NAME>`)
  at run time; the value is added to the redactor and never stored, logged or templated.
* **GitHub writes** only through the compiled shapes + CAS verifier; `retries` on a
  write step is a validation error; an unsure write is never re-executed.
* **Answers** go through `Orchestrator::answer` with a fresh guard; only into sessions
  the same run started.
* **Fail closed**: validation error, untrusted file, unknown kind, unknown template
  path → nothing runs.
* Run history, step outputs and log lines in sqlite are redacted.

## Dry-run

`--dry-run` validates, renders every template it can (`<steps.x.outputs.y>` for
values not known yet) and prints what each step would do. Nothing is executed, not
even reads.

## Extending

Step kinds implement `neil_workflow::StepKind` and are registered in a
`neil_workflow::Registry`; a plugin can add kinds without touching the engine.
