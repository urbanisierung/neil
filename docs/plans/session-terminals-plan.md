# Session terminals: implementation plan (TDD)

Spec: [../design/session-terminals-eval.md](../design/session-terminals-eval.md). The
"Decisions (owner, 2026-12-06)" section (D1–D8) is binding. Scope: phase 1 + phase 2.

## Rules for every task

* Failing test first, then code. Before each push: `cargo fmt --check`, clippy
  (`--workspace --all-targets -D warnings`), `cargo test` of the touched crates, the bench
  budget gates of the touched crates, and the shipped build
  `cargo build -p neil-desktop --no-default-features --features gui,web,keychain`.
* Nothing blocks the UI thread or a PTY reader. No timers, no idle wakeups.
* Hooks live in Neil's data dir only (`<data>/shell/`, 0700 dir, 0600 files). No user rc
  file, no repo file is ever written.
* Manual shells get the allowlisted env (`process_env`) plus `NEIL_SESSION_ID` and the hook
  nonce (D4). No `local_env`, no tool secrets.
* Command lines are redacted before they leave the scanner's owner; they are stored only in
  the local db.

## Tasks

| Task | Owns | Tests |
|---|---|---|
| T1 OSC marks scanner | `crates/neil-vt/src/shellmarks.rs` (new), bench entry | split chunks, BEL/ST ends, nonce mismatch dropped, length cap, escape decode, no alloc on plain bytes (bench) |
| T2 Store | `crates/neil-storage/migrations/0020_shell_history.sql`, `crates/neil-storage/src/shell.rs` | insert/list/delete/clear, per-session cap 2000, global cap 50 000, search `LIKE` |
| T3 Command redaction | `crates/neil-runner/src/redact.rs` (`redact_command`) | `export TOKEN=…`, `set -x API_KEY …`, `Authorization:`/`Bearer`, `--password/--token/-p…`, `user:pass@` URLs, known values |
| T4 Hooks + shell lines | `crates/neil-backend/src/shell_hooks.rs` (new), `shell.rs` | init files written 0600 in the data dir only; bash/zsh/fish lines; `sh`/`cmd.exe` = no history; real bash in a PTY emits E/P/D with the nonce, leading space skipped |
| T5 Phase 1 UI: N shells | `gui/terminal.rs`, `view.rs` (tab model), `keymap.rs`/`registry.rs`, `actions.rs`, `gui/app.rs` | tab model reduce tests (open/close/limits 4 + 16, select), keys via `[[bind]]`, hand-off shell becomes tab 1 |
| T6 Lifecycle | `gui/terminal.rs`, `gui/app.rs` | terminate/archive close the session's shells; agent exit keeps them (D3) |
| T7 Perf probe | `crates/neil-ui/tests` or `scripts/` probe | 4 sessions x 4 idle shells: idle CPU / wakeups unchanged |
| T8 History wiring | `gui/terminal.rs` (records), `GuiHandle` hooks, `apps/neil-desktop` (db, redactor) | record written off-thread at `D`; busy db drops and counts; opt-out `[shell] history = false`; pause toggle |
| T9 History view | `gui/terminal.rs`, `view.rs` | list, copy, re-run (paste, no Enter), delete row, clear, export `.md`/`.sh` to a user-chosen file, search |
| T10 Docs | SPEC, user doc, CONFIG, audit row, backup note | — |

Order: T1–T4 in parallel (disjoint crates), T5–T7 (phase 1, one commit series), then T8–T10.

## Status (2026-12-06)

T1–T10 done. Probe (T7): 16 idle hooked bash shells, 10 s: 0.00 % CPU, 0.5 wakeups/s,
same as no shells. Open: zsh and fish hooks are generated and documented but were not run
here (no binaries); test them on macOS. fish sees the nonce until its config has run.
Sessions have no purge yet, so "delete rows on purge" (D5) waits for one; rows are deleted
by the caps, per row, or per session (History → clear).
