# 11 Lane tui9-instances: handoff (2026-12-11)

Branch `stage/tui9-instances`. Scope: [`11-strategy-r3-plan.md`](11-strategy-r3-plan.md)
§2.5, spec S5 in [`11-strategy-r2.md`](11-strategy-r2.md). Demo data only.

## Shipped

| Item | Where | Notes |
|---|---|---|
| Model and leader rule | `neil-core/src/instance.rs` | `Peer`, `Snapshot`, `leader()` (oldest live of the profile, else oldest live), `Slot`, one process-wide `Gate` (none installed = single instance: leader, `Slot::Run`). In memory only. |
| Registry file | `neil-storage/src/instances.rs` | `<data root>/instances.db`: own connection, WAL, 50 ms busy timeout, 0600 via `prepare_db_file` (symlinks refused), owner-only new dir. Tables `peers` (nonce, name, profile, pid, started_ms, beat_ms, sessions) and `claims` (slot key, nonce, at). A non-database file is moved to `instances.db.corrupt` once. `slot()` is the claim protocol. |
| Heartbeat and gate | `apps/neil-desktop/src/instances_cmd.rs` | Every 5 s on the blocking pool; first beat before the schedulers start; row removed on a clean exit. Hosted sessions = this db's sessions the orchestrator `is_live`. Random 12-byte nonce per start (pid reuse). |
| Schedules once | `neil-workflow/src/sched.rs` | One gate call: `Run` launches, `Done` saves the state and skips, `Wait` keeps the slot due (state not saved). |
| Subscriptions once | `apps/neil-desktop/src/subscribe.rs` | Config `[[subscription]]` polls only in the profile's leader (see Cut for `neil-subscribe/src/sched.rs`). |
| `I` card, `⧉`, live in, ask | `neil-tui/src/views/lanes/instances.rs` | Snapshot arrives as `Msg::Snap` from a 1 s watcher (`App::live`); views never touch the file. Details of a session live elsewhere do not take the keyboard on focus; `Enter`/`i` asks (`y`) or says the terminal is only in that window. |
| Status line | `instances::status_line`, called under Projects | `schedules: run by <name>` / `instances: unknown`; nothing for a single instance. |
| `neil instances [--json]` | `instances_cmd::run`, `cli.rs`, `main.rs` | Read only; a missing registry is not created. Capability `profiles.instances`. |
| Docs | `docs/PROFILES.md` (new section), `docs/SECURITY.md` (row), `docs/LANES.md` (`I`), `docs/CAPABILITIES.md`, `CHANGELOG.md` | |

Tests: `neil-storage/tests/instances.rs` (perms, symlink, WAL, columns, leader/follower,
takeover with a virtual clock and no lost or doubled slot, skipped slot does not stall a
follower, pid reuse, clean leave, locked registry fails fast, corrupt/missing file, two real
processes claiming 200 slots once); `neil-core` unit tests; `instances_cmd` table tests;
`neil-tui/tests/lanes_instances.rs` (snapshots `lanes_instances/` at 80x24, 120x40, 200x60).

## Cut or changed from the plan

- `neil-subscribe/src/sched.rs` has no leader check: its command watches come from each
  instance's own database, so they never double; gating them would stop a follower's own
  watches. The config subscriptions (shared config) are gated instead, in
  `apps/neil-desktop/src/subscribe.rs` (one `if`).
- The acceptance integration test "two processes of `neil demo`" is replaced: `neil demo`
  joins no registry (it writes nothing outside a temp dir). The two-process test spawns the
  storage test binary twice against one file; the takeover runs two registries on one file
  with a virtual clock.
- Takeover is within 20 s of the dead leader's last heartbeat, plus at most one 5 s
  scheduler tick.
- A click into a session pane that is live elsewhere still gives this window the keyboard
  (the pane's own mouse rule in `term/mod.rs`); only keys ask.
- Event-triggered workflows, PR subscriptions (lanes) and `neil wf serve` are not gated
  (own database or own process).

## Shared touch points changed

`lanes/mod.rs` (`pub mod`, `Msg::Instances`, `State::instances`, update arm, `I` arm, one
`instances::key` check, `EnterTerm` and `Focus(Details)` conditions), `lanes/view.rs`
(overlay, `active`, footer, `mark_rows`, details lines, pane banner, status line),
`views/status.rs` (`ELSEWHERE`), `app.rs` (`instances::watch`), `neil-ui/src/stage/keys.rs`
(`I` rows, `INSTANCES`), goldens (`howto.txt`, help snapshots), `neil-core/src/lib.rs`,
`neil-core/src/capabilities.rs`, `neil-storage/src/{lib.rs,db.rs}` (`prepare_db_file`
`pub(crate)`), `apps/neil-desktop/src/{cli.rs,main.rs,subscribe.rs}`.

## Gates

PROBE_AND_SIZE

## Kit gaps

None.
