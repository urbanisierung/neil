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

## 3. Flag verification (step 1)

Read on 2026-12-12 through a summarising fetcher; run `--help` once on a real install to
confirm (follow-up F1).

### Codex CLI (`codex`)

Source A: <https://developers.openai.com/codex/cli/reference> (redirects to
learn.chatgpt.com/docs/developer-commands?surface=cli).

| Use | Syntax | Status |
|---|---|---|
| TUI with first prompt | `codex "<prompt>"` (positional `PROMPT`) | verified (A) |
| Resume latest in this folder | `codex resume --last` ("most recent chat from the current working directory") | verified (A) |
| Resume by id | `codex resume <SESSION_ID>` | verified (A); not used (Neil cannot read the id) |
| Approvals / sandbox | `--ask-for-approval`, `--sandbox`; `--yolo` bypasses both | verified (A); Neil passes none |
| Home | `CODEX_HOME` (default `~/.codex`) | verified (A) |
| Token usage | `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-*.jsonl`, `token_count` events | **assumed** (third-party pages only) → usage `none` |

### Gemini CLI (`gemini`)

Sources C: <https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/cli-reference.md>,
D: <https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/session-management.md>.

| Use | Syntax | Status |
|---|---|---|
| Interactive with first prompt | `gemini -i "<prompt>"` (`--prompt-interactive`) | verified (C) |
| Non-interactive (not used) | `-p` | verified (C) |
| Resume latest (per project) | `gemini --resume latest` | verified (C, D) |
| Approvals | `--approval-mode default\|auto_edit\|yolo\|plan` | verified (C); Neil passes none |
| Sessions | `~/.gemini/tmp/<project_hash>/chats/` | verified (D) |
| Token usage | `/stats` in the TUI; no file schema found | **assumed** → usage `none` |

### aider (`aider`)

Sources E: <https://aider.chat/docs/config/options.html>, F:
<https://aider.chat/docs/usage/commands.html>.

| Use | Syntax | Status |
|---|---|---|
| First message | `--message` sends one message **then exits** | verified (E) → not used |
| Interactive with first message | none found | verified absence (E) → Neil types the prompt (`prompt = "type"`) |
| Positional arguments | files to add to the chat | verified (E) → never the prompt |
| Resume | `--restore-chat-history` (reads `.aider.chat.history.md` in the folder) | verified (E) |
| Auto-yes | `--yes-always` | verified (E); Neil passes none |
| Token usage | `/tokens`, cost lines in the TUI only | verified that no file source exists → usage `none` |

Typing the prompt (`type`) reuses the bracketed-paste path that already serves Windows
`.cmd` shims: the text is pasted once the program switches bracketed paste on, then Enter.
That aider's prompt_toolkit input accepts it this way is **assumed** (F1).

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
| F1 | Run `codex --help`, `codex resume --help`, `gemini --help`, `aider --help` on real installs; confirm aider takes a pasted first message. |
| F2 | Codex usage reader from `$CODEX_HOME/sessions` once the format is documented. |
| F3 | Resume by session id (codex, gemini) once Neil can learn the id without reading the screen. |
