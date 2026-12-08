# Workflows

A workflow is a defined, repeatable task that neil runs for you: a TOML file with
inputs, triggers and an ordered list of steps. Examples ship in
[`examples/workflows/`](../examples/workflows).

```sh
neil wf list                         # every workflow neil can load (your own dirs)
neil wf show fix-ci                  # parsed definition + validation errors
neil wf run fix-ci --input pr=acme/api#42 --dry-run
neil wf run fix-ci --input pr=acme/api#42
neil wf history [fix-ci]             # last runs (sqlite)
neil wf log <run-id> [--follow]      # live / past log of one run
neil wf untrust <file>               # remove an old pin (`wf trust` is gone: it exits non-zero)
neil wf serve                        # schedules + event triggers in the foreground
neil wf schedule ls                  # scheduled workflows: on/off, next run, profile
neil wf schedule next morning-triage -n 5
neil wf schedule disable morning-triage   # enable | disable | reset (follow the file)
```

In the GUI the command palette lists **Run workflow: \<name\>** for every runnable
workflow that needs no inputs; the run log streams into the *Workflow log* overlay
(palette: **Workflow log**, Esc closes). Workflows with required inputs run from the CLI
or from triggers. Each scheduled workflow also gets **Schedule: run \<name\> now** and
**Schedule: enable / disable \<name\>**; the entry's detail shows the next run.

## Where workflows live

| Location | Loaded |
|---|---|
| `~/.config/neil/workflows/*.toml` (`$XDG_CONFIG_HOME/neil/workflows`, `%APPDATA%\neil\workflows`) | yours: trusted; next to your `neil.toml`; wins over `~/.neil/workflows` on a name clash |
| `~/.neil/workflows/*.toml` | yours: trusted |
| `<repo>/.neil/workflows/*.toml` | **never**: a repository can not add workflows. If such files exist Neil names them (`neil doctor`, `neil wf list`, the window banner) and says "copy to <your workflows dir> to use it" |

Only files in your own dirs are loaded, so all of them are yours and trusted. Copy a repository workflow there after you have read its `run` steps.

## File format

The exact format is `$defs/Workflow` of [neil.schema.json](neil.schema.json): `neil config explain workflow.step` lists each step kind with its keys, and `neil config check --file <file> --json` checks a workflow file before you install it ([AGENTS-CONFIG.md](AGENTS-CONFIG.md)).

```toml
name = "fix-ci"                       # [a-z0-9-], unique
description = "Ask Claude to fix the failing checks on a pull request"

[inputs.pr]
description = "owner/repo#number"
required = true

[[trigger]]                           # none = manual only
kind = "event"                        # manual | event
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
| `claude` | starts a Claude Code session (`prompt`, `repo`, `env`, `title`, `profile` — see [PROFILES.md](PROFILES.md); `profile` must be a literal name, shown by `--dry-run`; without it the session runs under the run's profile — `--profile` / `NEIL_PROFILE` / `default_profile` as resolved when the run (or the app) started (a scheduled run: the schedule's `profile`), never one switched to in the window since; `agent = "claude" \| "opencode"` (default: the profile's `default_agent`; opencode needs `where = "local"`, checked when the workflow loads — see [OPENCODE.md](OPENCODE.md)); `where = "local" \| "cloud"` and, for local, `dir` — literals, see [LOCAL.md](LOCAL.md); without `where` the profile's `default_location`) and waits until claude finishes its turn (`vt.idle`: the input box sits idle after work; a pending prompt or first-run screen is not finished) or the session exits. A finished turn completes the step with `status = "done"` and stops the session; an exit completes it with the session's status and fails unless the code is 0; on step `timeout` the session is terminated and the step fails | `session_id`, `status` (`done`, or `exited` / `failed` / `terminated`), `exit_code` (null after a finished turn) |
| `run` | runs a program by argv — **no shell is ever added**; `ok_codes` (default `[0]`); the child gets the run's profile as `NEIL_PROFILE`, so `neil …` in it (e.g. `neil anu post`) acts as that profile | `exit_code`, `stdout`, `stderr` (redacted, last 64 KiB), `json` when `json = true` |
| `wait` | `for = "5m"`, or polls `until` (CEL) every `every` (default `30s`) until `timeout`; with `pr = "o/r#n"` the poll also reads the pull request (`pr.state`, `pr.checks`) | `waited_secs` |
| `answer` | answers the pending prompt of a session this run started (`session`, `answer` = `y`/`n`/`enter`/`1`–`9`, optional `when` CEL over `question`); same guard as the UI. No pending prompt ⇒ error (use `retries`); `when` false ⇒ `answered = false`, nothing typed | `answered` |
| `notify` | desktop notification (`title`, `text`), redacted | — |
| `gh` | `action` = `view` / `checks` (read: the PR snapshot incl. `state`, `checks`) or `comment` / `auto_merge` / `approve` (write) on `pr = "o/r#n"`; only the existing compiled shapes; writes go through the CAS verifier. `approve` (see [Approve](#approve-never-unattended)) runs only in a run you confirm by hand | `json` (reads), `outcome` (writes) |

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

The child gets a **cleared environment**: only a portable baseline (`PATH`, `HOME`,
`USERPROFILE`, `APPDATA`, `SYSTEMROOT`, `TEMP`, `LANG`, `CARGO_HOME`, … — see
`neil_workflow::proc::BASELINE`), the names listed in `inherit_env = ["GOPATH"]`, and
the step's `env`. `inherit_env` may not name `NEIL_*`, `CLAUDE_*` or `ANTHROPIC_*`
variables (their values would not be redacted); use `{ secret = "name" }` instead.
On Windows a batch file needs its full name (`argv_windows =
["npm.cmd", "ci"]`).

`argv` is used unless an OS-specific `argv_linux` / `argv_macos` / `argv_unix` /
`argv_windows` matches (most specific first). A step without a matching argv fails
validation on that OS. Each argv element is templated on its own, so a value can
never split into more arguments. Templates are refused in **every** argument (validation
error, and checked again at run time) when:

* `argv[0]` (basename, case-insensitive, without `.exe` and a version suffix such as
  `python3.12`) is a shell (`sh`, `bash`, `zsh`, `dash`, `fish`, `ksh`, `cmd`, `pwsh`,
  `powershell`, …), a wrapper that runs another program (`env`, `nice`, `nohup`,
  `timeout`, `sudo`, `doas`, `xargs`, `busybox`, `stdbuf`, `setsid`, `time`, `ssh`, `wsl`,
  `npx`, …) or an interpreter of a script argument (`python*`, `node`, `deno`, `bun`,
  `perl`, `ruby`, `php`, `lua`, `osascript`, `awk`, `sed`, `make`, `find`, `jq`, …) —
  the full lists are `SHELLS` / `WRAPPERS` in `neil_workflow::kinds`;
* or any literal argument's basename is a shell (`["tool", "--via", "/bin/sh", …]`).

Pass such a value through `env` instead. At run time a templated argument whose
rendered value starts with `-` (on Windows also `/`) is refused — the step fails and
nothing is spawned — so a value cannot turn into an option (`--upload-pack=…`), unless
the argument follows a literal `--` (`argv = ["git", "fetch", "--", "${{ inputs.r }}"]`)
or its own literal text already starts with `-` (`"--title=${{ inputs.t }}"`). For
portable scripts prefer a program on every OS (`cargo`, `npm`, `just`, …) over shell.

## Triggers

| kind | fires |
|---|---|
| `manual` | palette / `neil wf run` (always allowed) |
| `event` | a neil event of `event` kind, e.g. `session.exited`, `pr.checks_failed`, `pr.commented`, `pr.changes_requested`; `if` CEL filters; `inputs` maps event fields |

Event triggers and schedules fire while the app (GUI or headless `neil`) or `neil wf
serve` runs. Events are read from the shared database, so a scheduler sees sessions hosted
by another neil process; running both is safe (each slot / event fires once).
A workflow runs at most once at a time; an event that fires while it runs is
skipped and logged. An event fires a workflow at most once (dedupe on event id).

`kind = "cron"` triggers were replaced by `[schedule]`; a file that still has one fails
validation with a message saying what to write instead.

## Schedules

```toml
[schedule]
cron = "30 8 * * 1-5"          # or: every = "2h"   (exactly one of the two)
timezone = "Europe/Berlin"     # IANA name; required with cron, start or end
profile = "work"               # required: the profile every scheduled run uses
start = "2027-01-04T07:00"     # optional window, wall clock in `timezone`:
end = "2027-06-30"             #   first run at/after start, none at/after end
enabled = true                 # default true; `neil wf schedule disable` overrides
host = "laptop"                # machine name; recommended when a step has where = "cloud"
jitter = "2m"                  # random delay in [0, jitter), at most 1h
missed = "run-once"            # skip (default) | run-once
overlap = "queue"              # skip (default) | queue
max_runtime = "45m"            # the whole run fails after this
inputs = { repo = "acme/api" } # literal values; must cover required inputs
```

The scheduler is built into neil: no cron, launchd or Task Scheduler entry is made, and
it behaves the same on Linux, macOS and Windows. It checks the **wall clock every few
seconds** instead of sleeping until the next run, so after sleep / wake or a clock change
it sees the real time on the next check. The next run, the on/off override and a queued
run are stored in sqlite (`wf_schedule`), so they survive a restart; edits to
`[schedule]` recompute the next run.

* **cron** — 5 fields (`m h dom mon dow`, `*`, `a-b`, `*/n`, `a-b/n`, lists; dom/dow
  as in classic cron) matched on the wall clock of `timezone`. The time-zone database is
  built into neil (identical on every OS). Across DST, every matching wall-clock time
  runs **once**: a time the clock skips (02:30 on a spring-forward night) runs at the
  moment of the jump (03:00); a time that occurs twice (01:30 on a fall-back night) runs at
  its first occurrence only. A cron that matches no real date (`0 0 30 2 *`) is an error.
* **every** — a fixed interval (at least `1m`), counted in real seconds from `start`
  (else from 1970-01-01T00:00Z, so `every = "1h"` runs on the hour UTC); DST does not move it.
* **jitter** — the delay is fixed per (workflow, slot), so every neil process agrees.
  Keep it smaller than the gap between runs; a slot whose delayed start passes the next
  slot absorbs it.
* **host** — names the machine that fires the schedule. A scheduled workflow with a
  `where = "cloud"` step warns without it (it still runs, with no host delay). Each host gets a fixed 0–90 s start delay
  (from its name), so two machines that share the file do not start the same cloud session
  at the same second. It adds to `jitter`.
* **missed** — a run is *missed* when its time passed more than 2 minutes ago without a
  run (neil was closed or the machine slept). `skip`: log it and wait for the next slot.
  `run-once`: one catch-up run now, however many slots were missed.
* **overlap** — a slot that comes while the workflow still runs: `skip` logs and drops
  it; `queue` keeps **one** run and starts it when the current one ends (a further slot
  while one is queued is dropped).
* **max_runtime** — the run is stopped and marked failed; `run` children are killed, a
  `claude` session keeps running (unlike a step `timeout`, which terminates the step's session).

Scheduled runs go through the same engine and guards as a manual run — trust pin,
validation, `run` / secret / GitHub-write rules — and use **exactly the schedule's
`profile`** for the host (session profile, notify bridges, secrets); a `claude` step's own
literal `profile` still wins for that step. There is no fallback to the app's active or
default profile: a missing profile is a validation error, a profile that is not configured
makes the workflow invalid (`neil wf show` says so). **Schedule: run \<name\> now** uses
the same profile; `neil wf run` keeps using `--profile` / the active profile. Each slot runs
at most once across processes (dedupe key `sched:<slot>` in `wf_runs`); the run's trigger is
`schedule`, `schedule:missed`, `schedule:queued` or `schedule:now`.

## Safety

* **Origin**: workflows come only from your own dirs; a repository's `.neil/workflows` is never loaded (it is named in a warning).
* **`run` is the only arbitrary command execution in neil**, and only from trusted
  files. No implicit shell, no templating into shell scripts, child killed on timeout.
* **Secrets**: `{ secret = "name" }` (`[a-z0-9][a-z0-9_-]*`, no consecutive `-`/`_`;
  checked at validation) reads `NEIL_SECRET_<NAME>` from neil's environment
  (`NEIL_SECRET_<NAME>__<PROFILE>` — two underscores — under a profile other than
  `default`, as for Slack; see [PROFILES.md](PROFILES.md#secrets)),
  else the OS keychain entry `neil secret set <name>` wrote for the active profile
  (`keychain` build feature). The value is added to the run's redactor and never stored,
  logged or templated. Missing ⇒ the step fails.
* **GitHub writes** only through the compiled shapes + CAS verifier, and only when the
  repository is in `[[repos]]` with a `policy` that allows the action (auto-merge also
  needs `review_flow.auto_merge`) and the shape is enabled under `[write.*]`. `retries`
  on a write step is a validation error. The write journal is persistent: an unsure write
  is never re-executed, and the same comment body is never posted twice to one PR.
* **Approve** is never unattended: a workflow with a `gh` `approve` step may have no
  `[schedule]` and no event trigger (validation error), the palette refuses to start it,
  and `neil wf run` refuses it without `--confirm-approve`. See below.
* **Answers** go through `Orchestrator::answer` with a fresh guard; only into sessions
  the same run started.
* **Fail closed**: validation error, untrusted file, unknown kind, unknown template
  path, bad schedule (unknown timezone, missing or unconfigured profile, …) → nothing runs.
* **Schedules** never widen what a workflow may do: the schedule's explicit profile,
  never a privileged default, and the same checks as a manual run.
* Run history, step outputs and log lines in sqlite (`wf_*` tables in `neil.db`) are
  redacted. A run whose process died is marked `interrupted` after 3 minutes without a
  heartbeat.

## Dry-run

`--dry-run` validates, renders every template it can (`<steps.x.outputs.y>` for
values not known yet) and prints what each step would do. Nothing is executed, not
even reads.

## Extending

Step kinds implement `neil_workflow::StepKind` and are registered in a
`neil_workflow::Registry`; a plugin granted `workflow-steps` adds kinds without touching the engine (built-ins win
on a name clash). Plugin kinds exist only in the app; `neil wf` on the command line sees the
built-ins and rejects a plugin kind as unknown. See [PLUGINS.md](PLUGINS.md).


## Results in the window

Each run's result (status, error, the last step's plain outputs) is listed in the Updates
drawer (`Shift+U`, see [UX.md](UX.md)). A failed run shows a toast. A run whose `claude` step
started a session also shows under "Workflow results" in that session's inspector.

## Approve: never unattended

A `gh` step with `action = "approve"` submits an approving review of `pr`, pinned to the
head commit Neil reads at that moment (`commit_id`). It takes no `body`.

```toml
name = "approve-release-pr"
[inputs.pr]
required = true
[[step]]
id = "approve"
kind = "gh"
action = "approve"
pr = "${{ inputs.pr }}"
```

```sh
neil wf run approve-release-pr -i pr=acme/api#42 --confirm-approve
```

Gates, all of them, in this order:

1. The run was started by hand (`neil wf run`, trigger `manual`) **and** with
   `--confirm-approve`. Without it the engine refuses the run before any step. A palette
   start, a `[schedule]` or an event trigger never runs an approve step (the last two are
   validation errors). `--dry-run` needs no confirmation and writes nothing.
2. The repository is in `[[repos]]`, its `policy` is `keelstack` or `bosun`, and
   `review_flow.approve = true`.
3. The write shape is enabled: `[write.approve] shape = "gh_pr_approve"`,
   `verify = "gh_pr_approved"`.
4. The CAS writer reads the PR again right before the write: the head is still the
   commit read at the start of the step, the PR is not yours (author or assignee; GitHub
   refuses a self-approve anyway), and it is ready (see [UX.md](UX.md), PR watch: not
   draft, no conflicts, not behind base, required checks green, no changes requested, no
   unresolved conversation). Anything changed: the step fails with the reason, nothing
   is written.
5. After the write, Neil reads the latest reviews and checks that your approval of that
   commit is there. An unsure write is never repeated.

The PRs view approves the same way, through the same writer: one PR (`shift+a`), all ready PRs that are not yours (`ctrl+shift+a`) or the PRs you marked (`space`, then `alt+a`), each after a confirm dialog that lists them (see [UX.md](UX.md)).

Neil never reads a token: `gh` approves with its own login. The approve is the only side
effect: no label, comment or branch update.
