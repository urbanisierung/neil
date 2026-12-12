# 12 Service lane handoff (`tui10-service`, 2026-12-12)

Plan: [`12-activities-r3-plan.md`](12-activities-r3-plan.md) §2.4. Spec: [`12-activities-r2.md`](12-activities-r2.md) S4.
User doc: [`docs/SERVICES.md`](../../SERVICES.md).

## What exists

| Piece | Where |
|---|---|
| `port_hint::find(line)` (pure; unit and property tests) | `crates/neil-core/src/port_hint.rs` |
| Kind `Service` (`service`, `⇄`, `a d`, `item`, `can_need`) | `crates/neil-core/src/kind.rs` (last row) |
| `service::Host` (PTY host of its own, argv via `shell_builder`, `process_env` scrub, ring of 5,000 redacted lines, restart policy, `service.state` / `service.out` on the bus, `shutdown` on drop), `Spec`, `View`, `Act`, `stop_on_signals`, `registry_key` | `crates/neil-orchestrator/src/service.rs` |
| One host per process, actions, folder (typed or `repo_checkout`), autostart, shutdown | `apps/neil-desktop/src/services.rs` |
| `KindView` (badge, Details pane with output, keys `s r b t`, `a d` field, suggestions) | `crates/neil-tui/src/views/lanes/kinds/service.rs` |
| Badge | `views/status.rs` `service` |
| Tests | `neil-orchestrator/tests/service.rs` (grandchild on drop and on SIGTERM, restarts ≤ 3, `once` exit 1 needs you, redaction and port, environment, no file in the folder), `neil-tui/tests/lanes_service.rs` (glyphs, 3 sizes `NO_COLOR` with two columns, keys, add flow and spec, flood probe), `typing.rs` row |

## Shared touch points changed

- `kind.rs`: one variant, one row. `kinds/mod.rs`: one `mod`, one arm, picker letters test.
- `views/home/store.rs`: `Snapshot::services`, `Store::service` (default: refused).
- `views/lanes/mod.rs`: `Op::Service` (one variant, one arm); `shown_watch` also true for a service row (output reload, `g` scrolls).
- `views/home/mod.rs` `watch_out` takes `service.out`; new `service_state`. `app.rs` bus loop: `service.state` reloads.
- `neil-ui` `keys::lanes`: `PICK_TOP` letters, new `SERVICE`. Goldens unchanged.
- Desktop: `main.rs` (mod, `services::spawn`, `services::shutdown` first in `Ready::shutdown`), `home_store.rs` (`snapshot` fills `services`, `service`, archive stops it), `instances_cmd.rs` (running services in `Peer::sessions` as `service:<id>`), `demo.rs` (appended `seed_services`: project "Widgets", two stopped services).
- `capabilities.rs` / `docs/CAPABILITIES.md` (`sessions.services`), `CHANGELOG.md`, `docs/LANES.md`, `docs/PROJECTS.md`, `docs/SECURITY.md`, `docs/SHELLS.md`, `site/nav.json`.
- `neil-orchestrator/Cargo.toml`: tokio feature `signal`.
- Fixtures: `home_projects.rs` gains a service row (snapshots regenerated).

## Decisions

- `o` and Enter show the output (the lanes' global `o` arm calls `target`, which must be the pane for Enter); opening the port is `b`. "Start with Neil" is `t` (`w` is the global catch-up).
- A restarted running service shows `↻` (one cell at 80 columns); State says how often.
- Output stays in memory (never in the database or on disk); the snapshot carries the host's view.
- `keep` restarts on failure by default (`Spec::restart`), at most 3 times, 0.5 s apart.
- Autostart runs 3 s after start and skips a service another live instance runs (`live_in`).
- A SIGKILL of Neil cannot be caught: the PTY hangup ends most programs; documented.

## Cut or deferred

- The add form is one field (`[once:] cmd [@ folder]`), not a three-field form; restart `no` only via a plan step's spec.
- Kind keys show in Details (one line) and `keys::lanes::SERVICE`; the lanes footer does not list per-kind keys yet (no caller of `KindView::keys`).
- Port leases (I17), `neil wf serve` keeping services, per-project auto-start: later (§6, P3).
- The flood probe is a debug sanity bound (250 ms p99 of reload + key + frame with 5,000 lines); the release probe stays G1's.
