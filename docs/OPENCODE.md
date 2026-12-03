# opencode sessions

Neil can run [opencode](https://opencode.ai) next to Claude Code. An opencode session is a
**local** session: the `opencode` TUI runs in a terminal on this machine, in the session's
working directory. There is no cloud mode for opencode.

## Start one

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

`opencode` with no arguments, in a PTY. The task goes in as one bracketed paste, then Enter,
the same as for Claude Code. The environment is the same allowlist as for a local Claude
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

Neil does not guess unsupported signals: an opencode session never shows a decision card or a
context percentage. Its info panel says "not supported for opencode". Watch its terminal to
see when it asks you something.

## Permissions

opencode's own `permissions` config (in `~/.config/opencode/` or the project's
`opencode.json`) decides what it may do without asking. Its default allows most actions.
Neil cannot set or check this. `permission_mode = "plan"` (read-only) is refused for opencode
sessions, because Neil cannot promise it. Other modes are ignored. Set the rules you want
in opencode's config before you use it in a directory you care about.
