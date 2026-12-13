# 18 · tui17-mention handoff

Branch `stage/tui17-mention`. Plan §2.4. Off by default; with `[mentions] enabled = false` no run starts.

## Done
- `neil-subscribe/src/mention.rs`: one `claude -p` search run per poll (all channels, by user id), `verify()` = local literal check (`<@ID>`, `<@ID|`, handle as a whole token; empty never matches). Model-reported flags are never trusted (H26). First poll only sets the cursor. `RunBudget` caps runs per day; the cap is persisted with the cursor.
- `neil-storage/src/mention.rs`: `mention_upsert` (`ON CONFLICT(channel,ts) DO NOTHING`), `mention_thread_rows`, `mention_set_state`, `should_notify(verified,is_new)`. `row_overlay.rs`: snooze write/read only (the remind lane owns the rest).
- `neil-tui .../kinds/slack.rs`: one row per thread. Keys `o d b s r` (`b` = snooze 1 day, since `w`/`z` are taken). `?` badge + `unverified ·` prefix, never "needs you". `s` uses the editable brief form (H20); `r` reply, Ctrl+S, via `ThreadPort::reply` on a job.
- `apps/neil-desktop/src/mention.rs`: leader-only poller, 15 s tick, cursor in `ui_kv` key `mention.state`, files one Slack activity per thread (unverified too), notifies `Mention` only for new verified rows.
- Demo rows (acme/widgets, `#reviews`, `C0DEMO1`, `U0DEMO1`) and NO_COLOR snapshots (80x24, 120x40, 200x60).

## Unverified
- **Connector search by user id: NOT verified.** No Slack connector is reachable in the cloud container. The prompt asks for it; the literal check makes a wrong or invented hit harmless (stored unverified). Check on the laptop: run one poll, look at `mention` rows with `verified=1`.
- The live poller was not run against a real `claude` or an OS notifier.
- The real `ThreadPort` is not wired (`NoPort`: "reply port not connected (tui17-thread)"). Wire `app.lanes.slack_port` after the thread lane merges.
- Snoozed rows are not hidden yet (remind lane). `docs/LANES.md` / `PROJECTS.md` rows not added.
- Storage does not redact (cannot depend on neil-runner); `poll` redacts before the excerpt reaches it.

## Checked
fmt, clippy `-D warnings`, `UPDATE_SNAPSHOTS=1 cargo test -p neil-tui`, tests of neil-subscribe, neil-storage, neil-core, neil-desktop mention. Full workspace run: 4839 passed, 0 failed.

## Issue text (cannot file)
"Verify Slack connector search by user id: a poll with `[mentions]` returns hits with `<@id>`; if not, switch the prompt to a text search of the handle."
