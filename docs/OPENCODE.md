# opencode sessions

Neil can run [opencode](https://opencode.ai) next to Claude Code. An opencode session is a
**local** session: the `opencode` TUI runs in a terminal on this machine, in the session's
working directory. There is no cloud mode for opencode.

Codex CLI, Gemini CLI, aider and your own agents work the same way: see
[AGENTS.md](AGENTS.md).

## Start one

- Terminal UI: select a project, press `a`, then `o` ("New opencode session"). The flow is
  the local one (repositories, working folder, prompt); the agent is preset and there is no
  model step. With `l` ("New local Claude session") an **Agent** step appears only when
  both agents are installed; it preselects the profile's `default_agent`.
- In the lanes an opencode session has the mark `◇` (Claude: `●`). Its Details name the
  agent and the limits in words: "no prompt detection (may be waiting)" and "resume not
  supported". Neil found no verified resume flag for `opencode`, so `Enter` on a failed
  opencode session does not resume it.

- New session wizard: pick `opencode` at the **agent** step (the profile's default is first).
- CLI: `neil spawn --local --agent opencode --task "…"`.
- Default for a profile:

```toml
[profiles.work]
default_agent = "opencode"   # needs default_location = "local"
default_location = "local"
work_dirs = ["~/src"]
```

A child session uses its parent's agent.

## Config

| Key | Where | Default |
|---|---|---|
| `global.opencode_bin` | your own config only | `opencode` on `PATH` |
| `profiles.<p>.opencode_bin` | your own config only | `global.opencode_bin` |
| `profiles.<p>.default_agent` | your own config; fixed by the layer that adds the profile | `claude` |

A `./neil.toml` in a working directory cannot set the program paths (they are not in the
allowlist). A later config layer cannot change them either.

`neil doctor` shows whether opencode was found (an optional check).

## How Neil runs it

`opencode --prompt "<prompt>"` in a PTY: the task is an argument, nothing is typed into the
terminal (`--prompt` is the TUI's own "prompt to use" flag). The environment is the same allowlist as for a local Claude
session (plus the profile's `local_env`). The profile's `CLAUDE_*` variables are not passed.

## What works and what does not

| Signal | opencode |
|---|---|
| Live terminal, typing, stop, resize | works |
| Stalled / resumed (no screen change for `thresholds.watchdog_secs`) | works (screen fingerprint) |
| Exit and exit code | works |
| Pending permission prompt ("needs you", answer from Neil, notifications for it) | **unsupported** |
| Context usage (status line, `/context`, `context_warn_pct`) | **unsupported** |
| claude.ai session id, cloud links | not applicable |
| Registered CLI tools (`neil tools`) | **unsupported** (claude argv only; not passed) |
| `permission_mode` | **not applied** (see below) |

One low-confidence hint exists: when an opencode session prints nothing for 3 s while the
terminal cursor shows, its state is `maybe_waiting` (blue, no notification) until the next
output. It is not a decision card and cannot be answered from the board.

Neil does not guess unsupported signals: an opencode session never shows a decision card or a
context percentage. Its info panel says "not supported for opencode". Watch its terminal to
see when it asks you something.

## Permissions

opencode's own `permissions` config (in `~/.config/opencode/` or the project's
`opencode.json`) decides what it may do without asking. Its default allows most actions.
Neil cannot set or check this, and `permission_mode` is **not applied** (including `plan`).
Nothing is refused. Neil warns instead: the first opencode session of a run records a
`session.warning` event, and `neil doctor` shows the warning under the opencode line. Set the
rules you want in opencode's config before you use it in a directory you care about.

## Choosing the agent

- The wizard's agent step is shown only when opencode is installed (on `PATH`, or at
  `global.opencode_bin` / the profile's `opencode_bin`) and the session is local. Otherwise
  the step is skipped and the session uses claude.
- A workflow step can pick an agent: `agent = "claude" | "opencode"` (default: the profile's
  `default_agent`). opencode cannot run in the cloud; a workflow that asks for it with a
  cloud location is rejected when it loads. See WORKFLOWS.md.
