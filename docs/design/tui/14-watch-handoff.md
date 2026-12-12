# 14 Watch lane handoff (`tui12-watch`, 2026-12-12)

Design: [`14-watch-design.md`](14-watch-design.md). User doc: [`docs/WATCHES.md`](../../WATCHES.md).

## What exists

| Piece | Where |
|---|---|
| Parsers (pure, bounded): `Parser` (`auto` detection from argv), `Watcher` (`feed`, `finish`, `reset`, `summary`), `Summary` | `crates/neil-core/src/watch.rs` (13 unit tests) |
| Recorded demo output (namespace `demo`, pods `widgets-*`) | `crates/neil-core/tests/fixtures/watch/` |
| Saved commands: `Command`, `user(cfg)`, `parse_repo`, `read_repo` (read only, 64 KiB, 64 commands, `cwd` inside), `for_project` (project, global, repo; user hides repo), `problems` | `crates/neil-core/src/commands.rs` |
| Config `[[command]]` (`CommandEntry`), user layer only (`narrow.rs`), validation (`validate.rs`), config docs rows, capability `sessions.watches` | `config/schema.rs`, `narrow.rs`, `validate.rs`, `docs.rs`, `capabilities.rs`, `docs/CONFIG.md`, `docs/CAPABILITIES.md`, `docs/neil.schema.json` |
| Host: `Spec` gains `name`, `parser`, `ok`, `fail` (+ `of_command`, `parser()`); `View` gains `watch`, `name`, `line`; parser fed on the reader thread; `service.needs` on the rising edge; `PASS_THROUGH` env | `crates/neil-orchestrator/src/service.rs` |
| Host tests with fake `kubectl` / `docker` scripts | `crates/neil-orchestrator/tests/watch.rs` |
| Palette `!` (recent, saved, repo, typed; one job reads the commands) | `crates/neil-tui/src/views/lanes/commands.rs` |
| Row label from a reading (`Badge::row`), watch glyphs, `Watch` fact, Details table (10 worst rows) | `views/status.rs`, `views/lanes/rows.rs`, `views/lanes/kinds/service.rs` |
| Store: `commands`, `run_command`; `Op::Command` | `views/home/store.rs`, `views/lanes/mod.rs` |
| Desktop: `services::commands` (config + first checkout's repo file), `run_command` (upsert row `cmd:<project>:<name>`, restart or start), notification on `service.needs` | `apps/neil-desktop/src/services.rs`, `home_store.rs` |
| Demo: three `[[command]]` (pods, rollout, compose) and a `pods` row in Widgets | `apps/neil-desktop/src/demo.rs` |
| TUI tests and snapshots (80x24, 120x40: rows+Details, palette) | `crates/neil-tui/tests/lanes_watch.rs`, `tests/snapshots/lanes_watch/` |
| Docs | `docs/WATCHES.md` (in `site/nav.json` after services), `docs/SERVICES.md`, `docs/LANES.md`, `docs/SECURITY.md`, `CHANGELOG.md` |

## Decisions

- **Extends the service kind** (`⇄`); no new kind, **no migration**. A watch is a service whose
  spec names a parser (or whose argv `auto` detects). Old specs read as before. `watch_cmd`
  (`⟳`, interval poll) is unchanged.
- Any service now gets `auto` detection: an `a d kubectl get pods -w` row shows pod state too.
- "Recent" is the project's service rows sorted by `updated_at` (max 5): no new table.
  `!` `Enter` restarts the newest (`Act::Restart`, which starts a stopped one).
- One row per command per project: key `cmd:<project id>:<name>`. Running it again re-puts the
  spec (config changes apply) and restarts.
- A typed command gets its command line as its name (cut to 40, invalid characters dropped).
- Notification kind: `session_failed` (no new `NotifyKind`, so `[notify.kinds.session_failed]`
  gates it). Title `Watch needs you: <name>`, body the reading. A failed plain service now
  notifies too (`Service needs you: <title>`), once per run.
- `told` (sent) resets on every start: one notification per bad turn per run.
- A stopped watch never needs you; Details keep its last reading as `last: …`.
- `fail` patterns override every parser; `ok` speaks only when the parser has no reading.
- `once` + non-zero exit = failed + needs you for every parser except `none`; `kubectl-rollout`
  treats non-zero as failed in `watch` mode too.
- `folder()`: a relative `cwd` with a repository now resolves inside that checkout (needed for
  repo commands). `~/` and absolute paths are unchanged. A relative `@ folder` typed in `a d`
  on a project with a repo changes meaning accordingly.
- Env pass-through for services: `KUBECONFIG`, `DOCKER_HOST`, `DOCKER_CONTEXT`,
  `DOCKER_CONFIG`, `CONTAINER_HOST` (locations; values are never read or stored by Neil).
- The `!` hint is in `keys::lanes::PROJECTS` and `ACTIVITIES` after `Q`; it pushes `@ attach
  file` out of the 200-column footer (snapshots regenerated).

## Cut or deferred

- Interval re-run of `once` commands (`every = "10s"`): use `kubectl … -w` or `watch_cmd`.
- `--output-watch-events` is read (`ADDED`/`MODIFIED`/`DELETED`), but without it a deleted pod
  stays as `Terminating` in a `-w` table.
- No per-command notification switch; no editing commands from the palette (edit the config).
- Palette rows do not show live state; the rows in Activities do.
