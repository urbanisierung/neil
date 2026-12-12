> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# Session terminals: evaluation

Status: phase 1 + phase 2 built (plan: docs/plans/session-terminals-plan.md; user doc:
docs/SHELLS.md). Evaluation date: 2026-12-06.

Idea (owner): attach one or more plain shell terminals (no agent) to a
session. The user runs commands by hand. Neil keeps a history per
session, so the user can always see what was done by hand.

## Verdict

**Do lite.**

- Most of the base exists. A "Local terminal" (user `$SHELL` in a Neil
  PTY) already exists for the cloud hand-off
  (`crates/neil-ui/src/gui/terminal.rs`). It is a singleton:
  `static SHELL: Mutex<Option<Arc<LocalShell>>>` (terminal.rs:96).
  Phase 1 makes it N per session.
- The new value is the **command history**, not the terminal. Neil's
  terminal is an HTML render of a vt100 grid. It is not a replacement for
  the user's own terminal, and it must not try to be one.
- Store **commands only** (shell integration). Do not store scrollback in
  the MVP. Scrollback has a high secret risk and a high size cost for a low
  gain.

## Value against the user's own terminal

For:

- Correct cwd and a scrubbed env, with no setup. The shell opens in the
  session `work_dir` and uses the same env allowlist as the agent.
- One place per session. The agent output and the manual steps are side
  by side.
- An audit trail: "what did I do by hand on this session?" This answer
  survives app restarts. tmux and iTerm do not give it per task.
- A simple path to give manual context to the agent (opt-in paste).

Against:

- Users already have tmux, iTerm, or WezTerm. Neil's renderer is slower,
  has no ligatures or images, and synchronized output (mode 2026) is not
  honoured yet.
- Every extra PTY costs threads and memory (see Performance).

Conclusion: keep the terminal minimal. Put the effort into the history
list.

## Facts from current code

| Area | Now |
|---|---|
| PTY | portable-pty 0.9; `PtyHost::spawn_command_paste` (crates/neil-backend/src/pty.rs:227). 4 std threads per PTY: writer, reader (16 KiB buf), forwarder (parked, unparks pump via `activity::output_pending`), waiter. Pending cap 16 MiB, drops oldest. |
| VT | `neil_vt` vt100 engine, `SCROLLBACK = 2000` lines (vt100_engine.rs:41). OSC: title only. No OSC 7, no OSC 133. Unhandled OSC goes to `callbacks.unhandled_osc`, which is a no-op (vendor/vt100/src/callbacks.rs:69). |
| Shell spawn | `neil_backend::shell_command` / `shell_builder` (crates/neil-backend/src/shell.rs:15,26): `env_clear` + allowlist, `$SHELL` limited to known shells with `-l`, `cmd.exe` on Windows. |
| UI | `LocalTabBar` (terminal.rs:32) is the only tab concept. Keys come from window events. `Mode::Terminal{id}` sends all keys except `TermLeave` (gui/app.rs ~:2173, ~:2507). |
| Keys | `ActionSpec` registry (crates/neil-ui/src/registry.rs) with `Scope::View`; user `[[bind]]` overrides. |
| Session cwd | No per-session git worktree (docs/SPEC.md:11; worktree manager is only proposed). Local session cwd = `work_dir`, inside profile `work_dirs`. Cloud sessions have no local dir. |
| Lifecycle | PTYs die with the app. `Orchestrator::recover()` marks orphans `failed` + `session.lost`. No reattach. `PtyHost::terminate` kills the process tree (SIGTERM, SIGKILL after 2 s; Windows `taskkill /T /F`). |
| Storage | SQLite, migrations 0001..0019, `session_events(id, session_id, ts, kind, data)`. No event retention. No PTY transcript on disk. |
| Secrets | `neil_runner::Redactor`: known secret values + env names with token/secret/password/passwd/api_key. Values < 8 chars are skipped. Events are redacted before storage. |
| Agent context | Prompt only. Diary rule: nothing goes into a prompt automatically (docs/DIARY.md:34). |
| Search | `Orchestrator::vt_search` over live in-memory lines only. No transcript export. |

## Design for the MVP and later phases

### What "history" means

| Option | Gain | Risk | Size |
|---|---|---|---|
| A. Commands only (shell integration) | Clean list: cmd, cwd, exit code, time, duration | Secrets in command lines (`export X=…`, `curl -H "Authorization: …"`) | ~200 B / command |
| B. Full scrollback | Complete record | Secrets in output (`env`, `cat .env`, `kubectl get secret -o yaml`), large | MB per terminal |
| C. Both | All | Sum of both | Sum of both |

**Recommend A.** Add B later only as an explicit "Save snapshot"
action per terminal (user-initiated, redacted, capped).

How to get command text:

- OSC 133 (A/B/C/D) gives prompt, command start, output start, and exit
  code. It does **not** carry the command text.
- Use the VS Code form `OSC 633 ; E ; <cmd> ; <nonce>`. The `preexec`
  hook emits it. Also emit OSC 7 (cwd) and `133;D;<exit>`.
- The hook sends the line as typed. Text typed into a no-echo prompt
  (`sudo`, `ssh` passwords) never goes through `preexec`, so it is not
  captured. This is a strong reason to prefer hooks over reading the
  screen between marks B and C.
- Nonce: a random value per terminal, set in the hook env. Neil ignores
  E/D records with a wrong nonce. A program that prints fake sequences
  (`cat evil.txt`) cannot add fake history rows.

How to install the hooks with no side effects:

- Never edit `~/.bashrc`, `~/.zshrc`, fish config, or any file in the
  repo.
- Write a small init script to the Neil data dir (0600). Start the shell
  so that it loads the user rc file first and then the Neil hooks:
  - bash: `--rcfile <neil>/shell/bash-init` (sources `~/.bashrc`).
  - zsh: `ZDOTDIR=<neil>/shell/zsh`, whose `.zshrc` sources the user's
    `$ZDOTDIR` or `~/.zshrc`.
  - fish: `fish -C 'source <neil>/shell/neil.fish'`.
  - Other shells (`sh`, `cmd.exe`): a terminal with no history. The tab
    shows "no history (shell not supported)".
- Opt-out: a setting `[shell] history = false`, a per-terminal "pause
  recording" toggle, and the common convention of a leading space
  (`HISTCONTROL=ignorespace`), which skips the line.

### Secret leakage controls

1. Every command line goes through `Redactor` before the write
   (known secret values + name patterns).
2. Extra command-line patterns: `export|set -x NAME=…` where NAME
   matches the secret-name list; `Authorization:`/`Bearer …`;
   `--password|--token|-p<value>`; URLs with `user:pass@`. The value
   becomes `[redacted]`.
3. A leading space means "do not record".
4. Never store output in the MVP.
5. Neil never reads token files or the keychain for this feature. It
   only sees what the shell hook sends.
6. The history is in the local db only (0600). It is not in events sent
   to the web surface. Backup includes it (same rules as the db).
   Restore covers it.
7. Add a row to docs/design/secret-exposure-audit.md.

Residual risk: a secret shorter than 8 characters, or one in an
unknown format, can still be stored. Document this. The user can delete
single rows or the full history of a session.

### Storage and retention

- Migration `0020_shell_history.sql`:
  `shell_commands(id, session_id, term, ts_start, ts_end, cwd, cmd, exit,
  redacted INTEGER)`, index `(session_id, id)`.
  Use a separate table, not `session_events`, so retention and delete
  are simple and the board does not read these rows.
- Size: ~200 B per row. A cap of 2000 rows per session is ~400 KB. A
  global cap of 50 000 rows (~10 MB) prunes the oldest rows first.
- Rows are deleted when the session is purged. Archive keeps them.
- Writes: one row at `133;D`. The write goes on the db writer through
  `spawn_blocking`. It is never done in the PTY reader or the UI thread.
  If the db is busy, drop the row and count it (no back-pressure into
  the PTY).

### cwd, env, shell

- cwd: the session `work_dir` (local session). For a cloud session:
  the current hand-off `shell_dir` (profile roots). If a worktree manager
  comes later, use the worktree.
- env: `shell_builder` (env_clear + allowlist). Add `NEIL_SESSION_ID`
  and the hook nonce only. Do not pass the profile `local_env` or tool
  secrets by default. Open decision D4.
- shell: `$SHELL` if it is in the known list, else `sh`. Windows:
  `cmd.exe` now; PowerShell with hooks in a later phase.

### Lifecycle

- Open on demand. No terminal is created when a session starts.
- Max 4 terminals per session and 16 in total (configurable).
- The agent exits: the terminals stay open. Users often run tests after
  the agent is done.
- Terminate or archive of the session: `PtyHost::terminate` on all its
  terminals.
- App quit: kill all (same as agent PTYs).
- App restart: terminals are not restored. The history is kept. The tab
  bar shows "Reopen" (same cwd). Reattach would need a daemon
  (tmux-like), which is out of scope.

### UI and keys

- A tab row under the session terminal: `Agent | sh 1 | sh 2 | + |
  History`. Reuse and generalise `LocalTabBar`. Replace the `SHELL`
  singleton with `HashMap<(SessionId, u8), Arc<LocalShell>>`, and
  replace `shell_of(id)` with "the selected tab of id".
- "History" is a list view, not a PTY: time, cwd (short), command, exit
  badge, duration. Actions: copy, re-run in the active shell (pastes,
  no Enter), delete row, export.
- Keys: in `Mode::Terminal` all keys go to the PTY. So the new actions
  use the `TermLeave` prefix: `TermLeave` then `t` (new shell), `1`..`5`
  (tab), `w` (close), `h` (history). Add `ActionSpec` entries with
  `Scope::View`, so `[[bind]]` can change them.
- Show a small "recording" dot on a tab when history is on. The user
  must see that commands are stored.

### Performance

Each terminal costs:

- 4 std threads (they block in read/park; zero wakeups when idle).
- A VT engine with 2000 lines of scrollback: about 1–4 MB at 200
  columns (estimate; measure).
- A pending buffer of up to 16 MiB, only if output is not drained.

Rules to keep the budgets (idle CPU < 0.5 % target, ~15 wakeups/s):

- A hidden tab still gets `feed` (cost only when output arrives), but
  is never rendered or snapshotted.
- No timers. The history list loads on tab open (read connection,
  blocking thread) and updates on the `133;D` signal.
- OSC 133/633/7 parsing in `unhandled_osc`. It is bounded by the
  existing OSC length cap. No per-byte allocation.
- New gates: `cargo bench` for parse with OSC marks; a probe with
  4 sessions x 4 idle shells. The idle CPU and wakeups must not change
  in a measurable way.
- Option: a lower scrollback (500 lines) for manual shells, to save
  memory. Decision D6.

### Cross-platform

- Linux and macOS: bash, zsh, and fish hooks in phase 2.
- Windows: ConPTY through portable-pty already works. `cmd.exe` has no
  hooks, so there is no history. PowerShell (`PSReadLine` + prompt
  function) is phase 3. `tree.rs` is `#[cfg(unix)]`; check the terminate
  path on Windows before release.
- macOS: the login shell is often zsh with `/etc/zprofile` path_helper.
  The `ZDOTDIR` wrapper must source it the same way as a normal login.
  Test on macOS (perf was never measured there).

### Export, search, agent

- Export: "Copy as Markdown" / save `.md` or `.sh` (commands only, with
  cwd and exit as comments). The file goes to a place the user selects.
  Never into the repo by default.
- Search: SQL `LIKE` over `shell_commands` in the History view. Later,
  feed the palette "search everything" (roadmap item 10).
- Agent (opt-in only): an action "Paste shell history into input" puts
  the last N redacted commands + exit codes into the agent input box.
  The user reads it and presses Enter. This matches the diary rule.
  No automatic injection, no MCP tool, no file on disk.

## Phased plan and effort

| Phase | Scope | Effort |
|---|---|---|
| 1. Terminals | N shells per session, tabs, keys, lifecycle, limits, cloud hand-off becomes tab 1, perf probe | 3–4 days |
| 2. History (MVP end) | Hook scripts for bash/zsh/fish, OSC 133/633/7 parse, nonce, migration 0020, redaction + patterns, History view, delete, export, opt-out, audit doc row, backup/restore | 5–7 days |
| 3. Extras | Opt-in paste to agent, palette search, PowerShell, "Save snapshot" of scrollback (redacted, capped 1 MiB) | 4–6 days |

**Recommended MVP = phase 1 + phase 2.** About 2 weeks for one
contributor, with tests.

## Risks

| Risk | Impact | Mitigation |
|---|---|---|
| Secret in a command line is stored | High | Redactor + patterns, leading-space skip, pause, delete; doc the residual risk |
| User rc file is broken by the wrapper | Medium | Source the user rc first; if the hooks fail, the shell still works (no history) |
| Fake history rows from program output | Medium | Nonce per terminal |
| Memory/threads with many shells | Medium | Caps (4/session, 16 total), lower scrollback, probe gate |
| Key conflicts with shell apps (vim, tmux) | Medium | `TermLeave` prefix only; no new direct chords in terminal mode |
| Users expect a full terminal (tmux reattach, splits) | Low | Doc that it is "lite"; do not add splits |
| Windows gap | Low | No history on `cmd.exe`; pwsh in phase 3 |

## Decisions (owner, 2026-12-06)

- **D1.** History on by default for supported shells, with a visible
  recording dot and a leading-space skip.
- **D2.** Commands only. No scrollback snapshot.
- **D3.** Shells stay open when the agent exits. Kill them on
  terminate, archive, or quit.
- **D4.** Manual shells get the allowlisted env only. No `local_env`, no
  tool secrets.
- **D5.** Retention caps: 2000 rows per session, 50 000 in total.
  Delete rows on purge only.
- **D6.** Scrollback: 2000 lines, the same as the agent. Lower it only
  if the perf probe shows a measurable cost. (Default, not asked.)
- **D7.** Cloud sessions: attach the local shell and its history to the
  cloud session id, as the hand-off does now. (Default, not asked.)
- **D8.** Limits: 4 shells per session, 16 in total.

Scope: phase 1 + phase 2. Phase 3 is not planned.
