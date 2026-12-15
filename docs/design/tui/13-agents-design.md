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
| `resume_id` | Arguments of a resume start of one known session; `{id}` (once) is the agent's own session id; empty = none | `resume_id` |
| `usage` | Source of token usage and of the agent's session id: `claude` (Neil's own reader, claude only), `codex`, `gemini` (session files), or `none` (Details show `—`) | `usage` (`codex`, `gemini`, `none`) |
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
"verified from source vX (file)" = read in the agent's open-source tree at that tag (session
files, token fields); the agents were not run against a login, so no real session file was
seen.

### Codex CLI (`codex`, 0.177.3)

| Use | Syntax | Status |
|---|---|---|
| TUI with first prompt | `codex [OPTIONS] [PROMPT]` | verified (0.177.3) |
| Resume latest in this folder | `codex resume --last` (`resume [SESSION_ID] [PROMPT]`; `--all` turns the folder filter off) | verified (0.177.3) |
| Resume by id | `codex resume <SESSION_ID>` (UUID or name) | verified (0.177.3); used when Neil read the id from the rollout file (F3, §4) |
| Approvals / sandbox | `-a/--ask-for-approval`, `-s/--sandbox`, `--dangerously-bypass-approvals-and-sandbox`. **There is no `--yolo` in 0.177.3** (the earlier doc said so; Neil never passed it) | verified (0.177.3); Neil passes none |
| Home | `CODEX_HOME` (default `~/.codex`) | seen in `--help` ("`$CODEX_HOME/<name>.config.toml`") |
| Session files | `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-YYYY-MM-DDTHH-MM-SS-<thread-uuid>.jsonl` (a revert writes `…-<thread-uuid>_<rollout-uuid>.jsonl`; a compressed `.jsonl.zst` sibling is not read) | verified from source `rust-v0.177.3` (`codex-rs/rollout`, `codex-rs/history`); not run against a login |
| Rollout lines | `{timestamp, type, payload}`; `session_meta` (`id`, `cwd`, `timestamp`, `parent_thread_id` for a sub-agent), `turn_context` (`model`), `event_msg` `token_count` (`info` null or `{total_token_usage, last_token_usage}`), `token_usage_record` (`model`, `thread_token_usage`), `compacted` (`latest_token_usage_record`) | verified from source `rust-v0.177.3` (`codex-rs/history/src/rollout_payload.rs`, `codex-rs/protocol/src/protocol.rs`). Old files: a bare first line `{id, timestamp, instructions}` with no `cwd` (id yes, folder no) |
| Token usage | latest cumulative total (`total_token_usage` or `thread_token_usage`), not a sum; `TokenUsage` = `{input_tokens, cached_input_tokens, cache_write_input_tokens, output_tokens, reasoning_output_tokens, total_tokens}` | verified from source `rust-v0.177.3` (`protocol.rs`) → usage `codex`. `codex migrate-rollouts` ("paginated" history) keeps the file name and place per the source; whether the pages keep token lines in the same file is **not verified** (such a file reads as no usage) |

### Gemini CLI (`gemini`, 0.73.0)

| Use | Syntax | Status |
|---|---|---|
| Interactive with first prompt | `gemini -i "<prompt>"` (`--prompt-interactive`: "execute the prompt and continue in interactive mode"). The positional `query` also starts interactive | verified (0.73.0) |
| Non-interactive (not used) | `-p` | verified (0.73.0) |
| Resume latest (per project) | `gemini --resume latest` (`-r`; also an index number) | verified (0.73.0) |
| Approvals | `--approval-mode default\|auto_edit\|yolo\|plan`, `-y/--yolo` | verified (0.73.0); Neil passes none |
| Resume by id | `gemini --resume <sessionId>` (also `latest`, an index) | verified from source `v0.73.0` (`packages/cli/src/utils/sessionUtils.ts`); used when Neil read the id (F3, §4) |
| Sessions | `<gemini dir>/tmp/<projectId>/chats/session-<YYYY-MM-DDTHH-MM>-<first 8 of the id>.jsonl` (older versions `.json`; sub-agents in `chats/<parentSessionId>/`, not read). `<gemini dir>` = `$GEMINI_CLI_HOME` or the home, plus `/.gemini` | verified from source `v0.73.0` (`chatRecordingService.ts`, `config/storage.ts`, `utils/paths.ts`); not run against a login |
| Project id | `<gemini dir>/projects.json` = `{"projects": {"<absolute path>": "<short id>"}}`; fallback `tmp/<id>/.project_root` holds the path; legacy folder = SHA-256 hex of the path | verified from source `v0.73.0` (`config/projectRegistry.ts`, `config/storage.ts`) |
| Session JSONL | first line `{sessionId, projectHash, startTime, lastUpdated, kind}`; message records `{id, type, timestamp, tokens?: {input, output, cached, thoughts?, tool?, total}}`; updates `{"$set":…}`, `{"$patch":…}`, `{"$rewindTo": id}` | verified from source `v0.73.0` (`chatRecordingTypes.ts`, `chatRecordingService.ts`) → usage `gemini`: the sum over the kept `gemini` messages. `input` repeats the context each call, so this is **billed** tokens (as Claude's reader sums), not the conversation size |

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
That aider's input accepts a bracketed paste is **verified from source** `v0.86.2`
(`aider/io.py`, a `prompt_toolkit` `PromptSession`, which handles bracketed paste by
default). It was **not run live**: aider checks its model and key at start and stops without
a key. aider writes no session id and no usage file, so it has no `usage` reader and no
`resume_id`: it resumes with `--restore-chat-history` in the folder.

## 4. Decisions

- **Agent stays a `Copy` enum.** Built-ins are variants; config agents are `Custom(AgentName)`
  with an interned name. Serialized as the plain name (no schema or DB change).
- **One generic backend** (`neil_backend::LocalAgentBackend`) runs every table agent but
  claude and opencode; opencode keeps its own backend (no behaviour change). Same
  environment isolation as opencode: allowlist + granted `local_env`, `CLAUDE_*` dropped,
  claude tool argv refused, `permission_mode` not applied.
- **Resume = the agent's resume argv in the old working folder**, no prompt. When Neil
  stored the agent's own session id (F3), `resume_id` is used (`codex resume <id>`,
  `gemini --resume <id>`): that session resumes. Else Codex and Gemini pick "the latest
  session of this folder"; if another session ran in the same folder later, that one resumes
  (said in Details and docs). Aider restores the folder's chat history.
- **The agent's session id** (F3) is read from the session file, never the screen. After a
  codex or gemini session starts, each tick (on the blocking pool) looks for the files of
  its working folder created since the spawn (Codex: `session_meta.cwd`; Gemini:
  `projects.json` to the `chats` folder). Exactly one file: its id is stored in
  `session_resume.claude_session_id`, which then holds the agent's own id for non-claude
  agents (no migration). Two or more files (two sessions of one folder started in the
  window), or none: the id stays unset and the resume falls back to the "latest" argv; a
  file whose id another Neil session already took is skipped. The id must be `[A-Za-z0-9._-]`,
  at most 128, not starting with `-`, or it is never stored or passed.
- **File reads never run on the UI thread.** The id lookup runs in the orchestrator's tick on
  `spawn_blocking`. The Details "Tokens" fact is read by a lanes job (`Store::agent_usage`, a
  job thread), cached per file by `(size, mtime)` and per session by the located path; the
  view only paints the cached result (`—` until it arrives or when no file is found). Only
  counters, ids, the folder and the model are read; message text is never parsed into a type.
- **Status**: every non-claude agent uses the soft "maybe waiting" signal; no decision cards.
- **Usage**: `codex` and `gemini` read the agent's own session files (`neil_core::ledger::
  agents`): Codex = the last cumulative total, Gemini = the sum of the kept model messages
  (`$rewindTo` and `removeIds` honoured, other `$patch` fields ignored). The Details show
  `Tokens 1.5k (in 1.2k, out 300)`. aider and added agents: `none` (`—`); an `[[agent]]` may
  set `usage = "codex"` or `"gemini"` for a fork that writes the same files. Not in the ledger
  or the limit forecasts (those stay Claude's): these numbers are shown only.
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
| F1 | Done (see §3). Source-verified: Codex session layout and `token_count`, Gemini sessions and token fields, aider's pasted first message. Not run live: any of them (all need a login or a key). |
| F2 | Done: readers for Codex and Gemini session files, wired into the Details "Tokens" fact. Open: paginated Codex pages (token lines may not be in the rollout file); a Gemini file over 64 MiB is read from its tail. |
| F3 | Done: the agent's id read from the session file, stored in `session_resume.claude_session_id`, used by `resume_id`. Open: a session started by `resume --last` gets no id (its file is older than the spawn). |
