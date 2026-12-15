# 13 Agents lane handoff (`tui11-agents`, 2026-12-12)

Plan: [`12-activities-r3-plan.md`](12-activities-r3-plan.md) §6 C10, P6. Design and flag
verification: [`13-agents-design.md`](13-agents-design.md). User docs:
[`docs/AGENTS.md`](../../AGENTS.md).

## What changed

| Piece | Where |
|---|---|
| `Agent` gains `Codex`, `Gemini`, `Aider`, `Custom(AgentName)` (interned name, still `Copy`); serialized as the plain name; schema is a pattern string | `crates/neil-core/src/local.rs` |
| Agent table: `AgentSpec`, `PromptAt` (`First`, `Last`, `Flag`, `Type`, `None`), `Usage`, `Idle`, `builtin`, `spec`, `bin`, `all`, `problems` | new `crates/neil-core/src/agents.rs` |
| Config `[[agent]]` (`AgentEntry`: name, label, bin, args, prompt, resume, usage); user layer only (`narrow.rs`); validation (`validate.rs`); `config explain` rows; Settings section "Agents"; capability `sessions.agents` | `config/{schema,narrow,validate,docs,profile}.rs`, `capabilities.rs`, `neil-tui` `lens/settings.rs` |
| `LaunchExtras.agent: Option<AgentLaunch>` (args + prompt place) | `neil-backend/src/backend.rs` |
| `LocalAgentBackend` (generic; same isolation as opencode); `PromptArg` owns its flag and adds `Last`, `Type` (paste once bracketed paste is on), `None` | new `neil-backend/src/local_agent.rs`, `local_claude.rs` |
| Fleet route `Table` (`FleetBackend::with_agents`), wired in the app | `fleet.rs`, `apps/neil-desktop/src/wire.rs` |
| Spawn fills `extra.agent` from the table; resume of a table agent = its `resume` argv in the old folder, no prompt; classify: resumable when it has a resume argv and the folder exists | `neil-orchestrator/src/{orchestrator,resume}.rs` |
| `Db::agent_sessions` (non-claude sessions); `Snapshot.agents`, `agent_of`, `last_agent` | `neil-storage/src/resume.rs`, `neil-tui` `home/store.rs` |
| Picker rows `AgentChoice` (label, mark, installed, hint); `Store::agents` returns them; desktop `agent_choices` lists Claude + installed + configured | `home/store.rs`, `apps/neil-desktop/src/home_store.rs` |
| Local flow: last agent of the project first; missing agent = inline hint, not pickable; no Model step for non-claude | `neil-tui` `lanes/local.rs` |
| Row mark per agent (`⬢ ◈ ◊`, added `◇`); Details: label, limits, resume line, `Tokens —` | `lanes/rows.rs`, `lanes/view.rs` |
| Wizard `from = "agents"` lists every installed table agent (was opencode-only) | `neil-ui/src/wizard.rs` |
| Workflow step: any non-claude agent needs `where = "local"` | `neil-workflow/src/kinds.rs` |

## Keys

No new keys. The Agent step of `a l` (local session) now shows every installed or configured
agent. `a o` still presets opencode.

## Migrations

None. "Last agent per project" is derived from the newest local session row of the project.

## Tests

`neil-core` `agents.rs` unit tests, `tests/profiles.rs`; `neil-backend/tests/local_agent.rs`
(fake `codex`/`gemini`/`aider` scripts: argv, prompt place, typed prompt, resume argv, missing
program, fleet routing); `neil-orchestrator/tests/agents.rs` (table argv and bin, added
agent, cloud refused, lost session resume); `neil-tui/tests/lanes_add.rs` (codex row mark and
Details, last agent remembered, missing agent hint; snapshots `codex_row_120x40`,
`agent_missing_120x40`); desktop `agent_choices` unit test. No real agent CLI runs in CI.

## Decisions

- Claude keeps its own backend and is never read from `[[agent]]` (`name = "claude"` refused).
- opencode keeps its backend and `opencode_bin`; `[[agent]] bin` for opencode is refused.
- Neil passes no approval or sandbox flag to any agent; users add them in `args`.
- Status detection is fixed: claude reads the screen, every other agent uses the soft
  "maybe waiting" signal. Not configurable (the orchestrator hot path has no config).
- Usage: `none` for all built-ins (Codex's `token_count` files are only documented by third
  parties). Details show `Tokens —`.
- aider's prompt is pasted (`type`): it has no "first message, stay interactive" flag. A
  typed prompt and `keep_sessions` do not combine (the holder path takes no paste); aider
  sessions are not kept across a restart of Neil.
- Unknown agent names parse (interned, at most 64 per process) so stored rows and the CLI
  work; `spec()` decides whether one is defined, `validate` checks `default_agent`.

## Follow-ups

| # | Item |
|---|---|
| F1 | Check flags with `--help` on real installs (design note §3); confirm aider takes the pasted first message. |
| F2 | Codex usage reader (`$CODEX_HOME/sessions/**.jsonl`) once the format is documented. |
| F3 | Resume by agent session id instead of "latest of this folder". |
| F4 | `neil doctor` lines for codex/gemini/aider (only shown when configured). |
| F5 | Demo rows (`neil demo`) for a codex and a gemini session. |
| F6 | Per-profile `bin` for table agents (today one program per agent). |
