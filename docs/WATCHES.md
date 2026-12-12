# Quick commands and watches

A watch is a command you run often, such as `kubectl get pods -w` or `docker compose ps`. Neil runs it for you and reads its output. The row shows the state at a glance. Details show a small table. When the state goes bad, the row needs you and Neil sends a notification.

A watch is a [service](SERVICES.md) (mark `⇄`) with a parser. It has the same safety rules and the same keys. Everything below uses demo names (namespace `demo`, pods `widgets-*`, repository `acme/widgets`).

## Run a command: `!`

In the lanes, select a project and press `!`. The command palette opens.

- First come the commands that ran in this project before, newest first (`↺`).
- Then your saved commands for this project, then your global ones, then the commands of the repository (marked `repo`).
- Type to filter. `↑` `↓` move. `Enter` runs the selected command. `Esc` closes.
- To run a command again, press `!` and then `Enter`. The newest command is always first.
- If you type a command that is not saved, the last line is `Run: <what you typed>`. Select it and press `Enter`. The text is `[once:] command [@ folder]`, as in `a d`.

Each command has one row in the project. When you run it again, Neil restarts that row. It does not add a new one.

## Save commands: `[[command]]`

Add commands to your own config file (`neil.toml`):

```toml
[[command]]
name = "pods"
argv = ["kubectl", "get", "pods", "-n", "demo", "-w"]
project = "Widgets"

[[command]]
name = "rollout"
argv = ["kubectl", "rollout", "status", "deploy/widgets-api", "-n", "demo"]
kind = "once"

[[command]]
name = "api logs"
argv = ["kubectl", "logs", "-f", "deploy/widgets-api", "-n", "demo"]
fail = ["(?i)panic", "ERROR"]
ok = ["listening on"]

[[command]]
name = "errors only"
argv = ["sh", "-c", "tail -f log/widgets.log | grep --line-buffered ERROR"]
cwd = "~/src/widgets"
```

| Key | Meaning | Default |
|---|---|---|
| `name` | The name in the palette and on the row. 1 to 40 letters, digits, spaces or `_ . : -`. | required |
| `argv` | The program and its arguments, as a list. | required |
| `project` | A project name or an `owner/name` repository. The command shows only there. | every project |
| `cwd` | The folder it runs in. `~/` is allowed. | the project's first repository checkout |
| `kind` | `watch`: runs until you stop it. `once`: runs one time; a non-zero exit needs you. | `watch` |
| `parser` | How Neil reads the output (see below). | `auto` |
| `ok` | Regular expressions. A matching line means all is well. | none |
| `fail` | Regular expressions. A matching line means the command failed. | none |
| `every` | Only with `kind = "once"`: run it again this long after the last run ended, such as `"10s"`, `"2m"` or `"1h"` (at least 5 seconds). | run once |
| `notify` | `true`: notify when it needs you. `false`: never. `"fail"`: only when it failed, not while it waits. | `true` |

Only your own config file can hold `[[command]]`. A project's `neil.toml` cannot add commands. `neil config check` names each problem, for example a pattern that is not a valid regular expression. At most 16 patterns per list, each at most 200 characters.

### Run again: `every`

`every = "10s"` on a `kind = "once"` command runs it again `every` after the last run ended. A run never starts while the one before still runs. Between runs the row keeps the last reading (and still needs you if the last run failed), so it does not flash. You get one notification when it turns bad, not one per run. Stopping the row, closing it or quitting Neil stops the reruns. `every` on a `watch` command is a config error (it runs all the time already).

## Commands from the repository

A repository can ship commands in `.neil/commands.toml`, in the same `[[command]]` form. Neil reads this file from the local checkout of the project's first repository when you press `!`.

- Neil only reads the file. It never writes it, and it writes nothing else into the repository.
- `project` is ignored there. `cwd` must be a folder inside the checkout (no `..`, no `~`).
- A command of yours with the same name hides the repository's command.
- The palette marks these commands `repo` and shows their full command line. Read it before you press `Enter`.
- The file can be at most 64 KiB and hold at most 64 commands.

## Parsers

`parser = "auto"` picks a parser from the command. If no parser fits and you set `ok` or `fail`, Neil uses `rules`. Otherwise it uses `none`.

| Parser | Picked for | What it reads |
|---|---|---|
| `kubectl-pods` | `kubectl get pods` (also `po`, `pod`, `-w`, `-o wide`, `-A`, `-o json`) | One row per pod: ready, status, restarts. A `-w` line replaces the pod's row. |
| `kubectl-rollout` | `kubectl rollout status` | `Waiting for …`, `successfully rolled out`, `error: …` |
| `docker-ps` | `docker ps`, `docker compose ps`, `docker-compose ps`, `podman ps` | One row per container: its status and health. Also `--format json`. |
| `rules` | `ok` or `fail` set | Each line against your patterns. The last match wins. |
| `none` | anything else | Only the exit code, as for a service. |

Your `fail` patterns apply with every parser. A match always makes the state bad.

### States

| Glyph | Meaning |
|---|---|
| `▶` | Runs, and all is well |
| `◔` | Waiting: pods `Pending`, `ContainerCreating`, `Init:…`, `Terminating`, or running but not ready; rollout in progress; container `(health: starting)`, `Created`, `Paused` |
| `✗` | Bad, needs you (`!` in front): pods `CrashLoopBackOff`, `Error`, `ImagePullBackOff`, `ErrImagePull`, `OOMKilled`, `CreateContainerConfigError`, `Failed`, `Evicted`, `Unknown`; rollout `error`; containers `(unhealthy)`, `Restarting`, `Exited` with a code that is not 0; a `fail` match; a `once` command that exits with a code that is not 0 |
| `✓` | Ended, and all was well |

The row shows the name and one line, for example `pods · 3 pods · 2 ready · 1 CrashLoopBackOff · 1 restart`. Details show `Watch` with the same line, then a table of the 10 worst rows, then the live output.

When a running watch changes from good to bad, Neil sends one notification: `Watch needs you: <name>` and the line. It uses the notification kind `session_failed`, so `[notify]` settings and quiet hours apply. Neil sends the next notification only after the watch was good again, or after you start it again. A stopped watch does not need you; Details keep its last reading. `notify = false` sends nothing for that command. `notify = "fail"` sends only when the state is failed (a bad status, a `fail` match, a non-zero exit), not for pods that only wait.

### Deleted pods

`kubectl get pods -w` never says that a pod was deleted: the row would stay `Terminating`. So for a pods watch that has `-w`, `--watch` or `--watch-only`, Neil runs the same command once without the watch flag every 30 seconds (same `-n`, `-A`, `-l`, `--field-selector`, `--context` and `-o wide`) and drops the pods the list no longer holds. It runs on its own thread, one at a time, with at most 1 MiB of output and 20 seconds, redacted like all output, and it never shows in the log. It stops with the row. Neil skips it for `--output-watch-events` (the events say deletions), for `-o json` and for flags it does not know.

## Safety

- Neil runs the `argv` you wrote. It runs no shell, unless you write one (`sh -c …`). Words are never expanded.
- Neil never reads a token, a kubeconfig or a Docker config. Your `kubectl` or `docker` reads them. A watch gets the same scrubbed environment as a service, plus `KUBECONFIG`, `DOCKER_HOST`, `DOCKER_CONTEXT`, `DOCKER_CONFIG` and `CONTAINER_HOST` if you set them. These say where a config is; they are not secrets.
- Output lines are masked for known token patterns before Neil keeps or reads them. Neil keeps at most 5,000 lines, in memory only. The parser keeps at most 64 table rows and 4 MiB of JSON.
- All reading happens on the watch's own threads, never on the screen's thread.
- Watches stop with Neil, as services do.
- Your saved commands live in your own config. Neil writes nothing into a repository, so other people who work on it see no change.

See also [Services](SERVICES.md) and the [security model](SECURITY.md).

## Live state and editing in the palette

A command that has a row shows its state in the palette: the glyph (`▶` `◔` `✗` `✓`) and the one-line reading. The data is the rows snapshot the lanes already hold; the palette polls nothing.

Press `Ctrl+E` on a saved command to edit it, or `Ctrl+N` to add one. The form has name, command (split like a shell, no expansion), kind, every, notify and project. `Space` or the arrow keys change kind and notify, `Up` and `Down` move between fields, `Enter` saves, `Ctrl+D` twice deletes, `Esc` goes back.

Neil writes only your own config file (the `[[command]]` list), as a background job: the new text is checked first, written to a temporary file and renamed into place. Comments, other tables and the formatting of lines you did not change stay as they were. A repository's `.neil/commands.toml` is never written: `Ctrl+E` on a repo command opens a copy for your config instead. Settings that the form does not show (`cwd`, `parser`, `ok`, `fail`) keep their values; edit those in the file.

