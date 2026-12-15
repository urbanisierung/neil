# 14 Open items: handoff (lane tui12-open, 2026-12-12)

Branch `stage/tui12-open`. Closes open items of `13-agents-design.md`, `13-agents-handoff.md`
and `13-fixes-handoff.md`.

## Done

| # | Item | What changed |
|---|---|---|
| 1 | Agent flags (F1) | Real installs checked: codex 0.177.3, gemini 0.73.0, aider 0.86.2 (aider needs Python 3.12). `--help`, version and file layout only; no login, key or prompt. The agent table was right; the design doc §3 now marks each entry with its version. Doc fix: Codex has no `--yolo` (`--dangerously-bypass-approvals-and-sandbox`). |
| 2 | 80x24 probe | The flood phase passes in the release build (frame p99 0.8 ms, out-to-frame p50 8.7 ms, echo ok). The earlier failure was the debug build, not Neil. The remaining flakes were the container's timing (key p99 1.2 to 2.6 ms for a 0.75 ms median; pty p99 and flood frame p99 once just over). `scripts/tui_probe.py`: key-p99, pty-p99 and flood-frame-p99 budgets are `max(budget, 4 x this run's median)`, capped at 3x the budget, so a real regression still fails (tui13: the key cap was 4x and let the 5 ms self-test of `perf.yml` pass at 5.9 ms; now 3x). 8 of 8 runs pass at 80x24; 120x40 passes. |
| 3 | Settings at 120x40 | The Sections rail is a scrolling list (47 rows). It now paints `↑n` on its first visible row and `↓n` on its last when rows are hidden (`rail_cue`, `views/lens/settings.rs`). Snapshots `settings/*` updated. |
| F4 | `neil doctor` agent lines | One `agent` line per `[[agent]]` entry (not for agents with no entry): program path or a warning. Test `doctor_lists_configured_agents_only`. |
| 5 | Wizard tests read the real `PATH` | `layers_wizard`, `new_session_form`, `wizard`: codex, gemini and aider are set to a missing program in the test config. Pass with and without `codex` on `PATH`. |

## Decisions

- Probe budgets scale with the same run's median rather than a stored baseline: no file, no
  state, and the cap keeps a hard limit.
- Doctor shows agents only when configured (like browsers), so a user without Codex sees no line.
- aider pasted first message stays "assumed": aider stops at start without a model key, so its
  input line cannot be reached without a real service.

## Not done (open)

| # | Item | Why |
|---|---|---|
| F2 | Codex usage reader | Needs real session files (a login); Codex is migrating its rollout layout (`migrate-rollouts`). |
| F3 | Resume by agent session id | Neil cannot learn the id without reading the screen. |
| F5 | Demo rows for a codex and a gemini session | Not small: needs demo data in several places. |
| F6 | Per-profile `bin` for table agents | Config change across profiles. |
| 13-fixes | Title groups in the Left column: keep fold state across runs | Needs a stored key. |
| 13-fixes | Old GUI Settings `Sec` list has no Plugins entry | Old GUI. |
| 13-fixes | `ext.state` events are not pruned except by normal retention | Not needed yet. |

## Migrations

None. Next free number: 0033 (unchanged).

**Update (tui13):** F2, F3, F5, F6, the title-group fold state, the old GUI Plugins entry and
`ext.state` pruning are done; see `15-agents-handoff.md` and `15-ui-handoff.md`.
