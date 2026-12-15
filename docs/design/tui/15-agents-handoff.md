# 15 Agents: handoff (lane tui13-agents, 2026-12-12)

Closes F2, F3, F5, F6 of `14-open-handoff.md` and two items of `13-fixes`.

## Done

| Item | What changed |
|---|---|
| F2 | `neil_core::ledger::agents` (codex, gemini readers): Codex = last cumulative total (`token_count.info.total_token_usage` or `token_usage_record.thread_token_usage`; bare, wrapped and null-info layouts; `.zst` ignored); Gemini = sum of kept `gemini` message tokens (honours `$rewindTo`, `$patch.removeIds`, `$set.messages`; old `.json`). `Usage::{Codex,Gemini}`. Details `Tokens` via a lanes job (off the UI thread, cached by size and mtime). |
| "assumed" facts | `13-agents-design.md` §3: marked "verified from source <version>" (codex rust-v0.177.3, gemini-cli v0.73.0, aider v0.86.2). Not run live. |
| F3 | `AgentWatch` (orchestrator) finds the agent's own id from session files by folder and spawn time; stored only when exactly one file fits, in `session_resume.claude_session_id`. Resume uses `resume_id` argv (`codex resume {id}`, `gemini --resume {id}`), else the old fallback. aider has no id. |
| F5 | Demo rows `codex-widgets`, `gemini-widgets` (`apps/neil-desktop/src/demo.rs`). |
| F6 | `[profiles.<p>.agent_bin]`; order: profile, `[[agent]] bin`, built-in; one resolver `Profile::agent_bin()`; doctor lists overrides. User config only. |
| 13-fixes | Old GUI Settings `Sec::Plugins` (read-only list); `ext.state` pruned to 200 per session (`Db::prune_kind`). |

## Decisions

- Agent id lives in the existing column (no migration); ambiguous matches leave it unset.
- Gemini usage is "billed" input (each message repeats context), like the Claude sum.
- Codex/Gemini usage is display-only (not in `usage_day` or forecasts).

## Not done

- Codex "paginated" history (`migrate-rollouts`): not found whether token lines stay in the rollout file; such a file reads as no usage.
- Old Codex bare-meta files have no cwd: cannot be matched to a folder.
- A `resume --last` start gets no new id (its file predates the spawn).
- Ledger ingest of Codex/Gemini usage (needs desktop `ledger_cmd.rs` work).
- Title groups fold state (13-fixes): needs a stored key.
- Nothing run against real codex/gemini/aider (no login).

## Migrations

None. Next free number: 0033.

## Upstream issue text

None.
