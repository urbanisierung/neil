# 14 Quick commands and watches: design (lane `tui12-watch`, 2026-12-12)

User doc: [`docs/WATCHES.md`](../../WATCHES.md). Builds on the service kind
([`12-service-handoff.md`](12-service-handoff.md)) and the kind table
([`12-activities-r3-plan.md`](12-activities-r3-plan.md)).

## 1. Goal

Start the commands you run every day (`kubectl get pods -w`, `kubectl rollout status`,
`docker compose ps`, `tail -f`, your own) with one key, and see their state at a glance: a
row glyph and one line ("4 pods · 3 ready · 1 CrashLoopBackOff"), a compact table in Details,
and "needs you" plus a notification when the state goes bad. Not a raw terminal.

## 2. Decision: extend the service kind, no new kind

A watch is a process Neil runs and keeps output for. The service kind (`⇄`, `a d`) already has
everything the hard constraints ask for: argv without a shell, scrubbed environment, its own
process group, stop with Neil (quit and signals), 5,000 redacted lines in memory, all reads on
threads of its own, bus events instead of polls, presence `⧉` in other instances.

A new `watch` kind would copy that host or share it behind a second kind. It would also clash
with `watch_cmd` (`⟳`, interval poll with a rising edge), which keeps its job. So:

- **Kind**: `service` (`⇄`). No new variant, no migration.
- **Spec** (`activity_spec`) gains optional `name`, `parser`, `ok`, `fail`. Old specs read as
  before (`parser` absent = `auto`).
- **Host** feeds each kept (redacted) line to a parser on the reader thread; the view carries
  a `Summary`. The UI thread only draws it.

Rejected: a new kind `watch` (copies the host, a second "watch" word next to `watch_cmd`);
parsing in the TUI (work on the UI thread, re-parse on every frame).

## 3. Saved commands (`[[command]]`)

```toml
[[command]]
name = "pods"
argv = ["kubectl", "get", "pods", "-n", "demo", "-w"]
project = "Widgets"            # optional: a project name or an `owner/name` repo; none = global
cwd = "~/src/widgets"          # optional; else the project's first repo checkout
kind = "watch"                 # `watch` (runs until stopped) or `once` (one run, exit code counts)
parser = "auto"                # auto | kubectl-pods | kubectl-rollout | docker-ps | rules | none
ok = ["successfully rolled out"]   # `rules`: regex; a match sets ok
fail = ["error", "panic"]          # `rules`: regex; a match sets failed and needs you
```

- User config only (like `[[agent]]` and `[open]`): a project `neil.toml` layer cannot add
  a command (narrowing merge keeps the user layer's list). Nothing is written to the repo.
- `.neil/commands.toml` in the project's first repository checkout is read **read-only** when
  it exists (same `[[command]]` shape; `project` is ignored there, `cwd` must be relative and
  inside the checkout). Its commands are marked `repo` in the palette and show their full argv
  before you start them. Neil never writes that file. Capped at 64 KiB and 64 commands.
- Names are unique per scope; a user command overrides a repo command of the same name.
- `argv` only. A shell runs only if you write it: `argv = ["sh", "-c", "kubectl … | grep x"]`.
- Validation (config load): name `[A-Za-z0-9][A-Za-z0-9 _.:-]{0,39}`, argv non-empty, regexes
  compile and are at most 200 characters, at most 16 patterns each, `kind`/`parser` known.

## 4. Quick start: `!`

`!` in the Activities lanes opens the command palette for the selected project:

- One list: commands started before in this project (newest first), then saved commands of
  the project, then global ones, then repo ones. Each line: name, `$ argv`, source.
- Typing filters fuzzily (`onboard::pick::fuzzy_filter`). Enter starts the selected one;
  Esc closes. Typing a command that matches nothing and pressing Enter runs it as typed
  (the `a d` text form: `[once:] cmd [@ folder]`).
- **One keystroke to rerun**: the newest command is first, so `!` `Enter` reruns it. On the
  row itself `r` restarts (as before).
- Starting a saved command files a service row in the project with key `cmd:<project>:<name>`.
  Starting it again reuses the row (restart if it runs). "Recent" is those rows, sorted by
  `updated_at`: no new table, no migration.

## 5. Parsers (pure, `neil_core::watch`)

`Watcher::new(parser)`, `feed(line)`, `finish(exit_code)`, `summary() -> Summary`.
`Summary { state: kind::State, needs, text, head, rows }`: `text` ≤ 200 chars, at most 64 rows
of at most 8 cells of at most 60 chars. Bad state = `State::Failed` + `needs`.

| Parser | Detects (`auto`) | Reads | State |
|---|---|---|---|
| `kubectl-pods` | `kubectl get po|pod|pods …` (table, `-w`, `-o wide`, `-A`, `-o json`) | header `NAME READY STATUS RESTARTS`; `-w` lines replace the pod's row; `RESTARTS` like `2 (5m ago)`; JSON `items[]` at exit | any pod `CrashLoopBackOff`, `Error`, `ImagePullBackOff`, `ErrImagePull`, `OOMKilled`, `CreateContainerConfigError`, `Failed`, `Evicted`, `Unknown` → failed + needs you; any `Pending`, `ContainerCreating`, `Init:…`, `PodInitializing`, `Terminating`, or Running and not all ready → waiting; else ok. Text: `N pods · R ready · <worst> · K restarts` |
| `kubectl-rollout` | `kubectl rollout status …` | `Waiting for …` → waiting; `successfully rolled out` → ok; `error:` / `exceeded its progress deadline` → failed | exit code ≠ 0 → failed |
| `docker-ps` | `docker ps`, `docker compose ps`, `docker-compose ps`, `podman ps` | header columns by offset; or one JSON object per line (`--format json`) | `(unhealthy)`, `Restarting`, `Exited (≠0)`, `Dead` → failed; `(health: starting)`, `Created`, `Paused` → waiting; `Up`, `Exited (0)` → ok |
| `rules` | `ok`/`fail` set | regex on each line; the last match wins | `fail` → failed + needs you |
| `none` | anything else | exit code only | the service glyphs as before |

`once` commands: a non-zero exit is failed + needs you whatever the parser said. A `watch`
command that ends while the parser says ok shows the exit as today.

## 6. Needs you and notifications

`View::needs()` is true when the summary needs you (as well as the old exit cases). The host
publishes `service.needs` on the rising edge (was fine, now needs you). The desktop app turns
it into a native notification (`session_failed` kind, so `[notify.kinds.session_failed]`
gates it), on a task, never on the UI thread. Title `Watch needs you: <name>`, body the
summary text (already redacted: it is built from kept lines).

## 7. Safety (hard constraints)

- argv only; no shell unless you write `sh -c`. Words are never expanded.
- Neil never reads a token or the kubeconfig: it runs your CLI, which reads them. The child
  gets the same scrubbed allow-list environment as every Neil child (`KUBECONFIG` is passed
  through only if it is in that list; it is a path, not a secret).
- Output lines are redacted before they are kept or parsed; the summary is built from kept
  lines only; nothing is written to disk or to the database except the spec (no env).
- The process tree stops with Neil (quit, SIGTERM, SIGHUP, SIGQUIT).
- Bounded: 5,000 lines, 2,000 chars per line, JSON buffer 4 MiB, 64 table rows.
- Off the UI thread: parsing runs on the host's reader thread; the palette list is built on
  the snapshot job (config + the repo file read there).
- Multi-contributor safe: commands live in the user config; the repo file is read only.

## 8. Tests

- Pure parser tests with recorded demo output (namespace `demo`, pods `widgets-*`).
- Host test with fake `kubectl`/`docker` scripts that print the recordings; summary, needs,
  `service.needs` once.
- Config: parse, validation, user-layer only, repo file read-only (no write, mtime unchanged).
- TUI: palette open/filter/Enter, row badge text, Details table; snapshots 80x24 and 120x40.
