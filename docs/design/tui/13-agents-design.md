# 13 Agents: design and flag verification (lane `tui11-agents`, 2026-12-12)

Plan: [`12-activities-r3-plan.md`](12-activities-r3-plan.md) §6 row C10 and P6. User docs:
[`docs/AGENTS.md`](../../AGENTS.md).

## 1. Goal

Codex CLI, Gemini CLI and aider run as `local` session rows, like opencode, with every session
feature: live terminal, typing, stop, resize, stall/resume detection, "maybe waiting", exit
code, nesting under a row, the project's lanes, resume after a failure. One table describes
each agent; adding an agent adds a row, not code.

## 2. The agent table

`neil_core::agents::AgentSpec` (one row per agent):

| Field | Meaning | Config key in `[[agent]]` |
|---|---|---|
| `name` | Stored in `sessions.agent`; `[a-z][a-z0-9_-]{0,23}` | `name` |
| `label` | Shown in the picker and Details | `label` |
| `bin` | Program (a path, or a name on `PATH`) | `bin` |
| `args` | Arguments before the prompt, every start | `args` |
| `prompt` | Where the first prompt goes: `arg` (last argument), `flag:<f>` (`<f> "<prompt>"`), `type` (typed into the terminal once it is ready), `none` | `prompt` |
| `resume` | Arguments of a resume start (in the old working folder); empty = no resume | `resume` |
| `usage` | Token source: `claude` (Neil's own reader) or `none` (Details show `—`) | `usage` |
| `idle` | Status source: `screen` (claude only) or `soft` ("maybe waiting" after a quiet screen) | fixed, not configurable |
| `mark` | Row glyph | fixed per built-in; `◇` for added agents |

Built-ins: `claude` (unchanged: its own backend, not read from the table except label and
mark), `opencode`, `codex`, `gemini`, `aider`. The user config can override a built-in
(except `claude`) field by field, and add new agents (`Agent::Custom`, an interned name; at
most 64 names per process). `[[agent]]` is read from the user config only (like `[open]`):
a project `neil.toml` or a later layer cannot change which program runs.

## 3. Flag verification

First read on 2026-12-12 through a summarising fetcher. Then checked on 2026-12-12 against the
real installs in a container: `codex-cli 0.177.3`, `gemini 0.73.0`, `aider 0.86.2` (aider
needs Python 3.12; 3.13 fails to build). Only `--help`, version output and file layout; no
login, no key, no prompt sent. "verified (vX)" = seen in that version's `--help`.

### Codex CLI (`codex`, 0.177.3)

| Use | Syntax | Status |
|---|---|---|
| TUI with first prompt | `codex [OPTIONS] [PROMPT]` | verified (0.177.3) |
| Resume latest in this folder | `codex resume --last` (`resume [SESSION_ID] [PROMPT]`; `--all` turns the folder filter off) | verified (0.177.3) |
| Resume by id | `codex resume <SESSION_ID>` (UUID or name) | verified (0.177.3); not used (Neil cannot read the id) |
| Approvals / sandbox | `-a/--ask-for-approval`, `-s/--sandbox`, `--dangerously-bypass-approvals-and-sandbox`. **There is no `--yolo` in 0.177.3** (the earlier doc said so; Neil never passed it) | verified (0.177.3); Neil passes none |
| Home | `CODEX_HOME` (default `~/.codex`) | seen in `--help` ("`$CODEX_HOME/<name>.config.toml`") |
| Token usage | `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl`, `token_count` events | **assumed**: a session file exists only after a model call (needs a login). Also `codex migrate-rollouts` moves "legacy local sessions to paginated thread history", so the layout is changing. → usage `none` |

### Gemini CLI (`gemini`, 0.73.0)

| Use | Syntax | Status |
|---|---|---|
| Interactive with first prompt | `gemini -i "<prompt>"` (`--prompt-interactive`: "execute the prompt and continue in interactive mode"). The positional `query` also starts interactive | verified (0.73.0) |
| Non-interactive (not used) | `-p` | verified (0.73.0) |
| Resume latest (per project) | `gemini --resume latest` (`-r`; also an index number) | verified (0.73.0) |
| Approvals | `--approval-mode default\|auto_edit\|yolo\|plan`, `-y/--yolo` | verified (0.73.0); Neil passes none |
| Sessions | `~/.gemini/tmp/<project>/...` (`--list-sessions`, `--session-id`, `--session-file` exist) | start-up creates `~/.gemini/tmp/<project>/.project_root`; the `chats/` folder is made at the first model call, so **assumed** |
| Token usage | `/stats` in the TUI; no file schema | **assumed** (needs a login) → usage `none` |

### aider (`aider`, 0.86.2)

| Use | Syntax | Status |
|---|---|---|
| First message | `--message/--msg/-m` and `--message-file/-f` send one message, process the reply, **then exit** ("disables chat mode") | verified (0.86.2) → not used |
| Interactive with first message | none in `--help`; `--load FILE` only runs `/commands` | verified absence (0.86.2) → Neil types the prompt (`prompt = "type"`) |
| Positional arguments | `FILE ...` files to edit | verified (0.86.2) → never the prompt |
| Resume | `--restore-chat-history` (default off); `--chat-history-file` default `.aider.chat.history.md` | verified (0.86.2) |
| Auto-yes | `--yes-always` | verified (0.86.2); Neil passes none |
| Token usage | `/tokens`, cost lines in the TUI only | verified that no file source exists in `--help` → usage `none` |

Typing the prompt (`type`) reuses the bracketed-paste path that already serves Windows
`.cmd` shims: the text is pasted once the program switches bracketed paste on, then Enter.
That aider's prompt_toolkit input accepts it this way is still **assumed**: aider checks its
model and key at start and stops without a key, so the input line cannot be reached here.

## 4. Decisions

- **Agent stays a `Copy` enum.** Built-ins are variants; config agents are `Custom(AgentName)`
  with an interned name. Serialized as the plain name (no schema or DB change).
- **One generic backend** (`neil_backend::LocalAgentBackend`) runs every table agent but
  claude and opencode; opencode keeps its own backend (no behaviour change). Same
  environment isolation as opencode: allowlist + granted `local_env`, `CLAUDE_*` dropped,
  claude tool argv refused, `permission_mode` not applied.
- **Resume = the agent's resume argv in the old working folder**, no prompt. Codex and Gemini
  pick "the latest session of this folder"; if another session ran in the same folder later,
  that one resumes (said in Details and docs). Aider restores the folder's chat history.
- **Status**: every non-claude agent uses the soft "maybe waiting" signal; no decision cards.
- **Usage**: `none` for all three; the row's Details show `Tokens —`. The table field is ready
  for a reader (F2).
- **Last agent per project**: derived, not stored. The picker preselects the agent of the
  newest local session row in the project, else the profile's `default_agent`. No migration;
  every instance sees the same answer.
- **Missing program**: the picker still lists every agent; a missing one shows an inline hint
  ("not installed: set `[[agent]] bin` or install it") and cannot be chosen. No dialog.
- **Permission flags**: Neil passes no approval or sandbox flag; the agent's own config
  decides (same as opencode). `docs/AGENTS.md` says how to set them via `args`.

## 5. Follow-ups

| # | Item |
|---|---|
| F1 | Done (see §3), except: aider pasted first message, Codex/Gemini session files and usage (all need a login). |
| F2 | Codex usage reader from `$CODEX_HOME/sessions` once the format is documented. |
| F3 | Resume by session id (codex, gemini) once Neil can learn the id without reading the screen. |
